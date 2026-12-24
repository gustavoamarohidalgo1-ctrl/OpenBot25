use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn posix_join(parts: &[&str]) -> String {
    let mut segments: Vec<String> = Vec::new();
    let mut absolute = false;
    for (index, part) in parts.iter().enumerate() {
        if index == 0 && part.starts_with('/') {
            absolute = true;
        }
        for segment in part.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    if segments.last().is_some_and(|last| last != "..") {
                        segments.pop();
                    } else if !absolute {
                        segments.push("..".to_string());
                    }
                }
                other => segments.push(other.to_string()),
            }
        }
    }
    let joined = segments.join("/");
    if absolute {
        if joined.is_empty() {
            "/".to_string()
        } else {
            format!("/{joined}")
        }
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

fn expand_folders_op(request: &Value) -> Result<Value, String> {
    let folders = string_list(request, "folders")?;
    let home = required_string(request, "home")?;
    let is_windows = required_bool(request, "isWindows")?;
    if is_windows {
        return Err(invalid());
    }
    let mut expanded: Vec<String> = Vec::new();
    for folder in &folders {
        if folder == "~" {
            expanded.push(home.clone());
        } else if let Some(rest) = folder.strip_prefix("~/") {
            expanded.push(posix_join(&[&home, rest]));
        } else {
            expanded.push(folder.clone());
        }
    }
    let mut result = Map::new();
    result.insert(
        "folders".to_string(),
        Value::Array(expanded.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn command_names_op(request: &Value) -> Result<Value, String> {
    let command = required_string(request, "command")?;
    let is_windows = required_bool(request, "isWindows")?;
    let names: Vec<String> = if is_windows {
        vec![format!("{command}.exe"), format!("{command}.cmd")]
    } else {
        vec![command]
    };
    let mut result = Map::new();
    result.insert(
        "names".to_string(),
        Value::Array(names.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn is_new_custom_agent_id(value: &str, reserved: &[String]) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 40 {
        return false;
    }
    let first_ok = bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit();
    let rest_ok = bytes[1..]
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-');
    first_ok && rest_ok && !reserved.iter().any(|name| name == value)
}

fn free_id(base: &str, taken: &[String], reserved: &[String]) -> Option<String> {
    for suffix in 1..=99u32 {
        let id = if suffix == 1 {
            base.to_string()
        } else {
            format!("{base}-{suffix}")
        };
        if !taken.contains(&id) && is_new_custom_agent_id(&id, reserved) {
            return Some(id);
        }
    }
    None
}

struct Preset {
    id: String,
    name: String,
    args: Vec<String>,
}

fn scan_rows_op(request: &Value) -> Result<Value, String> {
    let presets_raw = match request.get("presets") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut presets: Vec<Preset> = Vec::new();
    for item in &presets_raw {
        let Value::Object(record) = item else {
            return Err(invalid());
        };
        let id = match record.get("id") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let name = match record.get("name") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let args = string_list(&Value::Object(record.clone()), "args")?;
        presets.push(Preset { id, name, args });
    }
    let found_raw = match request.get("found") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut found: Vec<Option<String>> = Vec::new();
    for item in &found_raw {
        match item {
            Value::Null => found.push(None),
            Value::String(text) => found.push(Some(text.clone())),
            _ => return Err(invalid()),
        }
    }
    let mut taken = string_list(request, "takenIds")?;
    let reserved = string_list(request, "reservedIds")?;
    let mut seen: Vec<String> = Vec::new();
    let mut rows: Vec<Value> = Vec::new();
    for (index, preset) in presets.iter().enumerate() {
        let Some(Some(command)) = found.get(index) else {
            continue;
        };
        if seen.contains(command) {
            continue;
        }
        seen.push(command.clone());
        let Some(id) = free_id(&preset.id, &taken, &reserved) else {
            continue;
        };
        taken.push(id.clone());
        let mut row = Map::new();
        row.insert("id".to_string(), Value::String(id));
        row.insert("name".to_string(), Value::String(preset.name.clone()));
        row.insert("command".to_string(), Value::String(command.clone()));
        row.insert(
            "args".to_string(),
            Value::Array(preset.args.iter().cloned().map(Value::String).collect()),
        );
        rows.push(Value::Object(row));
    }
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "expandFolders" => expand_folders_op(&request),
        "commandNames" => command_names_op(&request),
        "scanRows" => scan_rows_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_agent_scan_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_agent_scan_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
