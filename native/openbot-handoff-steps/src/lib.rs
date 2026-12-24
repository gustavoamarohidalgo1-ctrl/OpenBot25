use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const STEP_LIMIT: usize = 1_000;
const OUTPUT_TAIL: usize = 600;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn first_units(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

fn last_units(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, ch) in text.char_indices().rev() {
        units += ch.len_utf16();
        if units > limit {
            return &text[index + ch.len_utf8()..];
        }
    }
    text
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn clip(text: &str, limit: usize) -> String {
    if utf16_len(text) > limit {
        format!("{}\u{2026}", first_units(text, limit - 1))
    } else {
        text.to_string()
    }
}

fn present(text: &Option<String>) -> bool {
    matches!(text, Some(value) if !value.is_empty())
}

fn reasoning_id(id: &str) -> bool {
    if id.ends_with(":reasoning") || id.ends_with(":thought") {
        return true;
    }
    match id.rfind(":thought:") {
        Some(start) => {
            let digits = &id[start + ":thought:".len()..];
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        }
        None => false,
    }
}

fn step_result(step: Option<String>) -> Value {
    let mut result = Map::new();
    result.insert(
        "step".to_string(),
        step.map(Value::String).unwrap_or(Value::Null),
    );
    Value::Object(result)
}

fn render_step(request: &Value) -> Result<Value, String> {
    let item_type = optional_string(request, "type")?;
    let status = optional_string(request, "status")?.unwrap_or_else(|| "unknown".to_string());
    let step = match item_type.as_deref() {
        Some("commandExecution") => {
            let command = optional_string(request, "command")?;
            if !present(&command) {
                None
            } else {
                let command = command.unwrap_or_default();
                let result = match request.get("exitCode") {
                    Some(Value::Number(code)) => format!("exit {code}"),
                    _ => optional_string(request, "exitText")?.unwrap_or(status.clone()),
                };
                let output = optional_string(request, "aggregatedOutput")?
                    .map(|value| js_trim(&value).to_string())
                    .filter(|value| !value.is_empty());
                let tail = output.map(|value| {
                    if utf16_len(&value) > OUTPUT_TAIL {
                        format!("\u{2026}{}", last_units(&value, OUTPUT_TAIL))
                    } else {
                        value
                    }
                });
                let head = format!("$ {} ({})", clip(&command, STEP_LIMIT - OUTPUT_TAIL), result);
                Option::Some(match tail {
                    Some(tail_text) => format!("{head}\n{tail_text}"),
                    None => head,
                })
            }
        }
        Some("fileChange") => {
            let raw_changes = match request.get("changes") {
                Some(Value::Array(items)) => items,
                _ => return Err(invalid()),
            };
            let mut rendered: Vec<String> = Vec::new();
            for change in raw_changes {
                let Value::Object(record) = change else { return Err(invalid()) };
                let path = optional_string(&Value::Object(record.clone()), "path")?;
                if present(&path) {
                    let kind = optional_string(&Value::Object(record.clone()), "kindType")?
                        .unwrap_or_else(|| "change".to_string());
                    rendered.push(format!("{kind} {}", path.unwrap_or_default()));
                }
            }
            if rendered.is_empty() {
                None
            } else {
                Option::Some(format!(
                    "files ({status}): {}",
                    clip(&rendered.join(", "), STEP_LIMIT)
                ))
            }
        }
        Some("mcpToolCall") => {
            let tool = optional_string(request, "tool")?;
            if !present(&tool) {
                None
            } else {
                let server = optional_string(request, "server")?.unwrap_or_else(|| "mcp".to_string());
                Option::Some(format!("tool {server}/{} ({status})", tool.unwrap_or_default()))
            }
        }
        Some("dynamicToolCall") => {
            let tool = optional_string(request, "tool")?;
            if !present(&tool) {
                None
            } else {
                let namespace = optional_string(request, "namespace")?;
                let prefix = match &namespace {
                    Some(value) if !value.is_empty() => format!("{value}/"),
                    _ => String::new(),
                };
                Option::Some(format!("tool {prefix}{} ({status})", tool.unwrap_or_default()))
            }
        }
        Some("toolCall") => {
            let name = optional_string(request, "name")?;
            if !present(&name) {
                None
            } else {
                let name = name.unwrap_or_default();
                Option::Some(format!("tool {} ({status})", clip(&name, STEP_LIMIT)))
            }
        }
        Some("webSearch") => {
            let query = optional_string(request, "query")?;
            if !present(&query) {
                None
            } else {
                let query = query.unwrap_or_default();
                Option::Some(format!("searched: {}", clip(&query, STEP_LIMIT)))
            }
        }
        Some("agentMessage") => {
            let id = optional_string(request, "id")?.unwrap_or_default();
            let phase = optional_string(request, "phase")?;
            if phase.as_deref() != Option::Some("commentary") || reasoning_id(&id) {
                None
            } else {
                let text = optional_string(request, "text")?
                    .map(|value| js_trim(&value).to_string())
                    .filter(|value| !value.is_empty());
                text.map(|value| format!("note: {}", clip(&value, STEP_LIMIT)))
            }
        }
        _ => None,
    };
    Ok(step_result(step))
}

fn decode_captured_steps(request: &Value) -> Result<Value, String> {
    let text = required_string(request, "text")?;
    let parsed: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    let mut result = Map::new();
    let Some(record) = parsed.as_object() else {
        result.insert("kind".to_string(), Value::String("invalid".to_string()));
        return Ok(Value::Object(result));
    };
    let mut entries: Vec<Value> = Vec::new();
    for (key, value) in record {
        if let Value::String(text) = value {
            let mut pair = Map::new();
            pair.insert("key".to_string(), Value::String(key.clone()));
            pair.insert("value".to_string(), Value::String(text.clone()));
            entries.push(Value::Object(pair));
        }
    }
    result.insert("kind".to_string(), Value::String("entries".to_string()));
    result.insert("entries".to_string(), Value::Array(entries));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "renderStep" => render_step(&request),
        "decodeCapturedSteps" => decode_captured_steps(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_handoff_steps_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_handoff_steps_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
