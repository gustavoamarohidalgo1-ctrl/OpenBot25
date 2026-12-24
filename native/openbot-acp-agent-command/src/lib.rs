use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const COMMAND_LIMIT: usize = 1024;
const ARGS_LIMIT: usize = 32;
const ARG_LIMIT: usize = 1024;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn has_forbidden(text: &str) -> bool {
    text.bytes().any(|byte| matches!(byte, 0 | b'\r' | b'\n'))
}

fn str_array<'a>(value: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let items = value.get(key)?.as_array()?;
    let mut out: Vec<&'a str> = Vec::new();
    for item in items {
        out.push(item.as_str()?);
    }
    Some(out)
}

fn command_form(command: &str, windows: bool, absolute: bool) -> Option<&'static str> {
    let length = command.chars().count();
    if length == 0 || length > COMMAND_LIMIT {
        return None;
    }
    if has_forbidden(command) {
        return None;
    }
    let bytes = command.as_bytes();
    if is_space(bytes[0]) || is_space(bytes[bytes.len() - 1]) {
        return None;
    }
    if command.starts_with("~/") {
        return Some("home");
    }
    let drive_path = windows
        && bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    if absolute || drive_path {
        return Some("path");
    }
    let mut chars = command.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let rest_count = command.chars().count() - 1;
    if rest_count > 127 {
        return None;
    }
    if chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-')) {
        Some("name")
    } else {
        None
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "commandForm" => {
            let command = field_str(&request, "command").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = field_bool(&request, "windows").ok_or_else(|| "invalidRequest".to_string())?;
            let absolute = field_bool(&request, "absolute").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                command_form(command, windows, absolute).map_or(Value::Null, |form| Value::String(form.to_string())),
            );
            Ok(Value::Object(result))
        }
        "argsValid" => {
            let args = str_array(&request, "args").ok_or_else(|| "invalidRequest".to_string())?;
            let valid = args.len() <= ARGS_LIMIT
                && args
                    .iter()
                    .all(|arg| arg.chars().count() <= ARG_LIMIT && !has_forbidden(arg));
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        "windowsScriptValid" => {
            let executable = field_str(&request, "executable").ok_or_else(|| "invalidRequest".to_string())?;
            let args = str_array(&request, "args").ok_or_else(|| "invalidRequest".to_string())?;
            let applicable = field_bool(&request, "applicable").ok_or_else(|| "invalidRequest".to_string())?;
            let valid = !applicable
                || !(executable.contains('"')
                    || args.iter().any(|arg| {
                        arg.is_empty()
                            || !arg.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric()
                                    || matches!(byte, b'_' | b'.' | b',' | b':' | b'=' | b'@' | b'+' | b'/' | b'\\' | b'-')
                            })
                    }));
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_agent_command_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_agent_command_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
