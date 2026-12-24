use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_sep(value: char, windows: bool) -> bool {
    value == '/' || (windows && value == '\\')
}

fn segments_of(path: &str, windows: bool) -> Vec<String> {
    let mut segments: Vec<String> = Vec::new();
    let mut current = String::new();
    for value in path.chars() {
        if is_sep(value, windows) {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
        } else {
            current.push(value);
        }
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

fn is_claude_settings_file(path: &str, windows: bool) -> bool {
    let segments = segments_of(path, windows);
    if segments.len() < 2 {
        return false;
    }
    let parent = segments[segments.len() - 2].as_str();
    let base = segments[segments.len() - 1].as_str();
    parent == ".claude" && (base == "settings.json" || base == "settings.local.json")
}

fn same_letters(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "isClaudeSettingsFile" => {
            let path = field_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = request
                .get("windows")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            bool_result(is_claude_settings_file(path, windows))
        }
        "sameLetters" => {
            let left = field_str(&request, "left").ok_or_else(|| "invalidRequest".to_string())?;
            let right = field_str(&request, "right").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(same_letters(left, right))
        }
        "writePath" => {
            let value = request
                .get("value")
                .ok_or_else(|| "invalidRequest".to_string())?;
            text_result(write_path(value))
        }
        "writableRoots" => {
            let roots = request
                .get("roots")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let temporary = request
                .get("temporary")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut combined: Vec<Value> = roots.clone();
            for item in temporary {
                if !item.is_string() {
                    return Err("invalidRequest".to_string());
                }
                combined.push(item.clone());
            }
            for item in roots {
                if !item.is_string() {
                    return Err("invalidRequest".to_string());
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(combined));
            Ok(Value::Object(result))
        }
        "isWriteTool" => {
            let tool_name =
                field_str(&request, "toolName").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(matches!(
                tool_name,
                "Write" | "Edit" | "MultiEdit" | "NotebookEdit"
            ))
        }
        "isSettingsFileName" => {
            let base = field_str(&request, "base").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(base == "settings.json" || base == "settings.local.json")
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_claude_workspace_sandbox_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_claude_workspace_sandbox_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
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

fn text_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    let stored = match value {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("value".to_string(), stored);
    Ok(Value::Object(result))
}

fn write_path(value: &Value) -> Option<String> {
    match value.as_str() {
        Some(text) if !text.is_empty() => Some(text.to_string()),
        _ => None,
    }
}
