use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_sep(value: char) -> bool {
    value == '\\' || value == '/'
}

fn chars_of(text: &str) -> Vec<char> {
    text.chars().collect()
}

fn text_of(chars: &[char]) -> String {
    chars.iter().collect()
}

fn root_len(chars: &[char]) -> usize {
    if chars.len() >= 2 && chars[0].is_ascii_alphabetic() && chars[1] == ':' {
        if chars.len() >= 3 && is_sep(chars[2]) {
            return 3;
        }
        return 2;
    }
    let mut root = 0;
    while root < chars.len() && root < 2 && is_sep(chars[root]) {
        root += 1;
    }
    root
}

fn trimmed(chars: &[char], root: usize) -> usize {
    let mut end = chars.len();
    while end > root && is_sep(chars[end - 1]) {
        end -= 1;
    }
    end
}

fn win32_dirname(path: &str) -> String {
    let chars = chars_of(path);
    let root = root_len(&chars);
    let end = trimmed(&chars, root);
    let mut sep_at: Option<usize> = None;
    for (index, value) in chars.iter().enumerate().take(end) {
        if is_sep(*value) {
            sep_at = Some(index);
        }
    }
    let Some(sep) = sep_at else {
        return ".".to_string();
    };
    if sep < root {
        return text_of(&chars[..root]);
    }
    let mut cut = sep;
    while cut > root && is_sep(chars[cut - 1]) {
        cut -= 1;
    }
    if cut == 0 {
        return text_of(&chars[..root.max(1).min(chars.len())]);
    }
    text_of(&chars[..cut])
}

fn win32_basename(path: &str) -> String {
    let chars = chars_of(path);
    let root = root_len(&chars);
    let end = trimmed(&chars, root);
    let mut sep_at: Option<usize> = None;
    for (index, value) in chars.iter().enumerate().take(end) {
        if is_sep(*value) {
            sep_at = Some(index);
        }
    }
    match sep_at {
        Some(sep) => text_of(&chars[sep + 1..end]),
        None => text_of(&chars[..end]),
    }
}

fn is_wsl_launcher(path: &str) -> bool {
    let parent = win32_basename(&win32_dirname(path)).to_lowercase();
    matches!(parent.as_str(), "system32" | "sysnative" | "windowsapps")
}

fn environment_variable(entries: &Value, name: &str) -> Result<Option<String>, String> {
    let Some(items) = entries.as_array() else {
        return Err("invalidRequest".to_string());
    };
    let wanted = name.to_lowercase();
    for item in items {
        let Some(pair) = item.as_array() else {
            return Err("invalidRequest".to_string());
        };
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let Some(key) = pair[0].as_str() else {
            return Err("invalidRequest".to_string());
        };
        let Some(value) = pair[1].as_str() else {
            return Err("invalidRequest".to_string());
        };
        if key.to_lowercase() == wanted {
            return Ok(Some(value.to_string()));
        }
    }
    Ok(None)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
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

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "isWslLauncher" => {
            let path = field_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_wsl_launcher(path))
        }
        "environmentVariable" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let entries = request.get("entries").ok_or_else(|| "invalidRequest".to_string())?;
            text_result(environment_variable(entries, name)?)
        }
        "whereCommandPath" => {
            let root = request.get("systemRoot").and_then(Value::as_str);
            text_result(Some(where_command_path(root)))
        }
        "gitBashPath" => {
            let root = request
                .get("root")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            text_result(Some(format!("{root}\\Git\\bin\\bash.exe")))
        }
        "bashPathCacheKey" => {
            let where_path = field_str(&request, "wherePath").ok_or_else(|| "invalidRequest".to_string())?;
            let cwd = field_str(&request, "cwd").ok_or_else(|| "invalidRequest".to_string())?;
            let path_value = request.get("pathValue").and_then(Value::as_str).unwrap_or("");
            let pathext = request.get("pathext").and_then(Value::as_str).unwrap_or("");
            text_result(Some(format!("pi-bash\u{0}{where_path}\u{0}{cwd}\u{0}{path_value}\u{0}{pathext}")))
        }
        "settingsHasShellPath" => {
            let settings = request.get("settings").ok_or_else(|| "invalidRequest".to_string())?;
            let found = settings
                .as_object()
                .and_then(|map| map.get("shellPath"))
                .and_then(Value::as_str)
                .map(|text| !text.trim().is_empty())
                .unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(found));
            Ok(Value::Object(result))
        }
        "gitBashCandidates" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut paths: Vec<Value> = Vec::new();
            for wanted in ["ProgramFiles", "ProgramFiles(x86)"] {
                let wanted_lower = wanted.to_lowercase();
                for item in entries {
                    let Some(pair) = item.as_array() else {
                        return Err("invalidRequest".to_string());
                    };
                    if pair.len() != 2 {
                        return Err("invalidRequest".to_string());
                    }
                    let Some(key) = pair[0].as_str() else {
                        return Err("invalidRequest".to_string());
                    };
                    let Some(value) = pair[1].as_str() else {
                        continue;
                    };
                    if key.to_lowercase() == wanted_lower && !value.is_empty() {
                        paths.push(Value::String(format!("{value}\\Git\\bin\\bash.exe")));
                        break;
                    }
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(paths));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn join_win32(root: &str, parts: &[&str]) -> String {
    let mut joined = root.to_string();
    for part in parts {
        if !joined.ends_with(['\\', '/']) {
            joined.push('\\');
        }
        joined.push_str(part.trim_start_matches(['\\', '/']));
    }
    joined
}

fn where_command_path(root: Option<&str>) -> String {
    join_win32(root.unwrap_or("C:\\Windows"), &["System32", "where.exe"])
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_pi_windows_shell_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_pi_windows_shell_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
