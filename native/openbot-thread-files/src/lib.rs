use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

struct ActionInput {
    action_type: Option<String>,
    path: Option<String>,
}

struct ThreadEntry {
    id: String,
    agent_id: String,
    paths: Vec<String>,
    folders: Vec<String>,
}

const FOLDER_COMMANDS: [&str; 11] = [
    "cd",
    "pushd",
    "ls",
    "dir",
    "find",
    "fd",
    "tree",
    "grep",
    "rg",
    "Set-Location",
    "Get-ChildItem",
];







fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(object: &'a Value, field: &str) -> Option<&'a str> {
    object.get(field).and_then(Value::as_str)
}

fn optional_string(object: &Value, field: &str) -> Result<Option<String>, String> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn required_string(object: &Value, field: &str) -> Result<String, String> {
    field_str(object, field).map(str::to_string).ok_or_else(invalid)
}

fn string_array(object: &Value, field: &str) -> Result<Vec<String>, String> {
    match object.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

fn has_glob(path: &str) -> bool {
    path.bytes().any(|byte| matches!(byte, b'*' | b'?' | b'['))
}

fn expand_home(path: &str, home: &str) -> String {
    if let Some(rest) = path.strip_prefix('~')
        && rest.starts_with('/')
    {
        return format!("{home}{rest}");
    }
    if let Some(rest) = path.strip_prefix("$HOME")
        && rest.starts_with('/')
    {
        return format!("{home}{rest}");
    }
    if let Some(rest) = path.strip_prefix("${HOME}")
        && rest.starts_with('/')
    {
        return format!("{home}{rest}");
    }
    path.to_string()
}

fn join_posix(cwd: &str, relative: &str) -> String {
    let absolute = cwd.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for segment in cwd.split('/').chain(relative.split('/')) {
        match segment {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            _ => parts.push(segment),
        }
    }
    if parts.is_empty() {
        return if absolute { "/".to_string() } else { ".".to_string() };
    }
    format!("{}{}", if absolute { "/" } else { "" }, parts.join("/"))
}

fn shell_words(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            } else if ch == '\\'
                && active == '"'
                && index + 1 < chars.len()
                && matches!(chars[index + 1], '$' | '`' | '"' | '\\' | '\n')
            {
                word.push(chars[index + 1]);
                index += 1;
            } else {
                word.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            started = true;
        } else if ch == '\\' && index + 1 < chars.len() {
            word.push(chars[index + 1]);
            index += 1;
            started = true;
        } else if is_js_space(ch) {
            if started || !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            started = false;
        } else {
            word.push(ch);
        }
        index += 1;
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

fn local_paths(words: &[String], home: &str) -> Vec<String> {
    words
        .iter()
        .map(|word| expand_home(word, home))
        .filter(|path| is_absolute(path) && !has_glob(path))
        .collect()
}

fn parse_actions(request: &Value) -> Result<Vec<Option<ActionInput>>, String> {
    match request.get("actions") {
        Some(Value::Array(items)) => {
            let mut actions = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Null => actions.push(None),
                    Value::Object(_) => {
                        actions.push(Some(ActionInput {
                            action_type: optional_string(item, "type")?,
                            path: optional_string(item, "path")?,
                        }));
                    }
                    _ => return Err(invalid()),
                }
            }
            Ok(actions)
        }
        _ => Err(invalid()),
    }
}

fn action_paths(
    cwd: Option<&str>,
    actions: &[Option<ActionInput>],
    types: &[String],
    home: &str,
) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for entry in actions {
        let Some(action) = entry else { continue };
        let (Some(action_type), Some(path)) = (&action.action_type, &action.path) else { continue };
        if !types.iter().any(|candidate| candidate == action_type) {
            continue;
        }
        if path.is_empty() {
            continue;
        }
        let expanded = expand_home(path, home);
        match cwd {
            Some(cwd_value) if !is_absolute(&expanded) => paths.push(join_posix(cwd_value, &expanded)),
            _ => paths.push(expanded),
        }
    }
    paths
}

fn paths_result(paths: Vec<String>) -> Value {
    let mut result = Map::new();
    result.insert(
        "paths".to_string(),
        Value::Array(paths.into_iter().map(Value::String).collect()),
    );
    Value::Object(result)
}

fn shell_read_paths(request: &Value) -> Result<Value, String> {
    let mode = required_string(request, "mode")?;
    let home = required_string(request, "home")?;
    let paths = match mode.as_str() {
        "actions" => {
            let cwd = optional_string(request, "cwd")?;
            let types = string_array(request, "types")?;
            let actions = parse_actions(request)?;
            action_paths(cwd.as_deref(), &actions, &types, &home)
        }
        "bash" => {
            let commands = string_array(request, "commands")?;
            let words: Vec<String> = commands.iter().flat_map(|command| shell_words(command)).collect();
            local_paths(&words, &home)
        }
        _ => return Err(invalid()),
    };
    Ok(paths_result(paths))
}

fn shell_work_folders(request: &Value) -> Result<Value, String> {
    let mode = required_string(request, "mode")?;
    let home = required_string(request, "home")?;
    let paths = match mode.as_str() {
        "actions" => {
            let cwd = optional_string(request, "cwd")?;
            let types = string_array(request, "types")?;
            let actions = parse_actions(request)?;
            let mut paths: Vec<String> = Vec::new();
            if let Some(cwd_value) = &cwd {
                paths.push(cwd_value.clone());
            }
            paths.extend(action_paths(cwd.as_deref(), &actions, &types, &home));
            paths.retain(|path| is_absolute(path));
            paths
        }
        "segments" => {
            let segments = string_array(request, "segments")?;
            let mut operands: Vec<String> = Vec::new();
            for segment in &segments {
                let words = shell_words(js_trim(segment));
                let Some((name, rest)) = words.split_first() else { continue };
                if FOLDER_COMMANDS.iter().any(|command| *command == name) {
                    for operand in rest {
                        if !operand.starts_with('-') {
                            operands.push(operand.clone());
                        }
                    }
                }
            }
            local_paths(&operands, &home)
        }
        _ => return Err(invalid()),
    };
    Ok(paths_result(paths))
}

fn append_paths(request: &Value) -> Result<Value, String> {
    let mut list = string_array(request, "list")?;
    let limit_raw = request
        .get("limit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let limit = usize::try_from(limit_raw).map_err(|_| invalid())?;
    let candidates: Vec<Option<String>> = match request.get("candidates") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Null => values.push(None),
                    Value::String(text) => values.push(Some(text.clone())),
                    _ => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let mut recorded = false;
    for candidate in candidates {
        let Some(path) = candidate else { continue };
        if !is_absolute(&path) {
            continue;
        }
        if let Some(position) = list.iter().position(|existing| existing == &path) {
            list.remove(position);
        }
        list.push(path);
        if list.len() > limit {
            list.remove(0);
        }
        recorded = true;
    }
    let mut result = Map::new();
    result.insert(
        "paths".to_string(),
        Value::Array(list.into_iter().map(Value::String).collect()),
    );
    result.insert("recorded".to_string(), Value::Bool(recorded));
    Ok(Value::Object(result))
}

fn entry_values<'a>(entry: &'a ThreadEntry, kind: &str) -> &'a [String] {
    if kind == "paths" { &entry.paths } else { &entry.folders }
}

fn thread_entries(request: &Value) -> Result<Value, String> {
    let agent_id = required_string(request, "agentId")?;
    let thread_id = optional_string(request, "threadId")?;
    let kind = required_string(request, "kind")?;
    if kind != "paths" && kind != "folders" {
        return Err(invalid());
    }
    let raw_entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut entries: Vec<ThreadEntry> = Vec::with_capacity(raw_entries.len());
    for item in raw_entries {
        entries.push(ThreadEntry {
            id: required_string(item, "id")?,
            agent_id: required_string(item, "agentId")?,
            paths: string_array(item, "paths")?,
            folders: string_array(item, "folders")?,
        });
    }
    let mut result: Vec<String> = Vec::new();
    for entry in &entries {
        if thread_id.as_deref() != Some(entry.id.as_str()) && entry.agent_id == agent_id {
            result.extend(entry_values(entry, &kind).iter().cloned());
        }
    }
    let preferred = thread_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .and_then(|id| entries.iter().find(|entry| entry.id == id));
    if let Some(preferred_entry) = preferred
        && preferred_entry.agent_id == agent_id
    {
        result.extend(entry_values(preferred_entry, &kind).iter().cloned());
    }
    Ok(paths_result(result))
}

fn tf_op_action_paths(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(items) = record.get("items").and_then(Value::as_array) {
        for item in items {
            let Some(path) = item.get("path").and_then(Value::as_str) else {
                continue;
            };
            if path.is_empty() {
                continue;
            }
            if item.get("keep") == Some(&Value::Bool(true)) {
                out.push(Value::String(
                    item.get("joined").and_then(Value::as_str).unwrap_or("").to_string(),
                ));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn tf_op_local_paths(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(items) = record.get("items").and_then(Value::as_array) {
        for item in items {
            if item.get("keep") == Some(&Value::Bool(true)) {
                out.push(item.get("expanded").cloned().unwrap_or(Value::Null));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "actionPaths" => tf_op_action_paths(&request),
        "localPaths" => tf_op_local_paths(&request),
        "shellReadPaths" => shell_read_paths(&request),
        "shellWords" => {
            let command = field_str(&request, "command").unwrap_or("");
            let words = shell_words(command);
            let rendered = Value::Array(words.into_iter().map(Value::String).collect());
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "shellWorkFolders" => shell_work_folders(&request),
        "appendPaths" => append_paths(&request),
        "threadEntries" => thread_entries(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_files_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_files_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
