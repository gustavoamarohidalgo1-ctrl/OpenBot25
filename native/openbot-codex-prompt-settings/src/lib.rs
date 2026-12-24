use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn dirname_posix(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    if end == 0 {
        return "/".to_string();
    }
    let Some(last_slash) = bytes[..end].iter().rposition(|byte| *byte == b'/') else {
        return ".".to_string();
    };
    let mut dir_end = last_slash;
    while dir_end > 0 && bytes[dir_end - 1] == b'/' {
        dir_end -= 1;
    }
    if dir_end == 0 {
        return "/".to_string();
    }
    path[..dir_end].to_string()
}

fn basename_posix(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    if end == 0 {
        return String::new();
    }
    let start = match bytes[..end].iter().rposition(|byte| *byte == b'/') {
        Some(last_slash) => last_slash + 1,
        None => 0,
    };
    path[start..end].to_string()
}

fn as_record(value: Option<&Value>) -> Option<&Map<String, Value>> {
    match value {
        Some(Value::Object(record)) => Option::Some(record),
        _ => None,
    }
}

fn get_string(record: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    match record.and_then(|record| record.get(key)) {
        Some(Value::String(text)) => Option::Some(text.clone()),
        _ => None,
    }
}

fn codex_prompt_settings(request: &Value) -> Result<Value, String> {
    let unfit: Vec<String> = match request.get("unfitSkills") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let mut settings = Map::new();
    settings.insert("features.tool_suggest".to_string(), Value::Bool(false));
    settings.insert("features.recommended_plugins".to_string(), Value::Bool(false));
    let read_raw = request.get("read").ok_or_else(invalid)?;
    if read_raw.is_null() {
        return Ok(Value::Object(settings));
    }
    let Some(read) = as_record(Option::Some(read_raw)) else {
        return Err(invalid());
    };
    let config = as_record(read.get("config"));
    if get_string(config, "model_reasoning_summary").is_none() {
        settings.insert(
            "model_reasoning_summary".to_string(),
            Value::String("auto".to_string()),
        );
    }
    let skills = config.and_then(|record| as_record(record.get("skills")));
    let own: Vec<Value> = match skills.and_then(|record| record.get("config")) {
        Some(Value::Array(items)) => items
            .iter()
            .filter(|item| item.is_object())
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let windows = request.get("windows").and_then(Value::as_bool) == Some(true);
    let mut named: BTreeSet<Option<String>> = BTreeSet::new();
    let mut folders: BTreeSet<String> = BTreeSet::new();
    for entry in &own {
        let record = as_record(Option::Some(entry));
        named.insert(get_string(record, "name"));
        if let Some(path) = get_string(record, "path") {
            let path = if windows { path.replace('\\', "/") } else { path };
            folders.insert(basename_posix(&dirname_posix(&path)));
        }
    }
    let added: Vec<Value> = unfit
        .iter()
        .filter(|name| {
            let short = match name.rfind(':') {
                Some(position) => &name[position + 1..],
                None => name.as_str(),
            };
            !named.contains(&Option::Some((*name).clone())) && !folders.contains(short)
        })
        .map(|name| {
            let mut entry = Map::new();
            entry.insert("name".to_string(), Value::String(name.clone()));
            entry.insert("enabled".to_string(), Value::Bool(false));
            Value::Object(entry)
        })
        .collect();
    if !added.is_empty() {
        let mut combined = own;
        combined.extend(added);
        settings.insert("skills.config".to_string(), Value::Array(combined));
    }
    Ok(Value::Object(settings))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "codexPromptSettings" => codex_prompt_settings(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_codex_prompt_settings_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_codex_prompt_settings_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
