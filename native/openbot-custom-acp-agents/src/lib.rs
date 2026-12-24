use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn is_word_char(item: char) -> bool {
    item.is_ascii_alphanumeric() || item == '_'
}

fn contains_case_insensitive(chars: &[char], needle: &str) -> bool {
    let wanted: Vec<char> = needle.chars().collect();
    if wanted.is_empty() || chars.len() < wanted.len() {
        return false;
    }
    (0..=chars.len() - wanted.len()).any(|start| {
        chars[start..start + wanted.len()]
            .iter()
            .zip(wanted.iter())
            .all(|(left, right)| left.to_lowercase().eq(right.to_lowercase()))
    })
}

fn is_denied_write(message: &str) -> bool {
    let chars: Vec<char> = message.chars().collect();
    let mut from = 0;
    while let Some(position) = (from..chars.len()).find(|start| {
        chars[*start..].len() >= 5
            && chars[*start..*start + 5]
                .iter()
                .zip("eperm".chars())
                .all(|(left, right)| left.to_lowercase().eq(right.to_lowercase()))
    }) {
        let before_ok = position == 0 || !is_word_char(chars[position - 1]);
        let after_ok = position + 5 >= chars.len() || !is_word_char(chars[position + 5]);
        if before_ok && after_ok {
            return true;
        }
        from = position + 1;
    }
    contains_case_insensitive(&chars, "operation not permitted")
        || contains_case_insensitive(&chars, "attempt to write a readonly database")
}

fn ca_op_for_child(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let params = record.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for (key, entry) in params.iter() {
        if key != "model" {
            out.insert(key.clone(), entry.clone());
        }
    }
    if let Some(session_id) = record.get("sessionId").and_then(Value::as_str) {
        out.insert("threadId".to_string(), Value::String(session_id.to_string()));
    }
    let agent_model = record.get("agentModel").and_then(Value::as_str).unwrap_or("");
    let default_model = record.get("defaultModel").and_then(Value::as_str).unwrap_or("");
    if !agent_model.is_empty() && agent_model != default_model {
        out.insert("model".to_string(), Value::String(agent_model.to_string()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ca_op_workspace_hint(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").and_then(Value::as_str).unwrap_or("");
    let trimmed = message.trim_end();
    let cleaned = trimmed.strip_suffix('.').unwrap_or(trimmed);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(cleaned.to_string()));
    Ok(Value::Object(result))
}

fn ca_op_routed_models(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let items = record.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let steering = flag("steersTurns");
    let mut out: Vec<Value> = Vec::new();
    if items.is_empty() {
        let mut entry = Map::new();
        entry.insert(
            "model".to_string(),
            Value::String(format!("{}/{}", text_of("configId"), text_of("defaultModel"))),
        );
        entry.insert("displayName".to_string(), Value::String(text_of("configName")));
        if steering {
            entry.insert("steersTurns".to_string(), Value::Bool(true));
        }
        out.push(Value::Object(entry));
    } else {
        for item in &items {
            if item.get("valid") != Some(&Value::Bool(true)) {
                continue;
            }
            let Some(mut entry) = item.get("item").and_then(Value::as_object).cloned() else {
                continue;
            };
            entry.insert(
                "model".to_string(),
                Value::String(item.get("encodedId").and_then(Value::as_str).unwrap_or("").to_string()),
            );
            entry.insert(
                "displayName".to_string(),
                Value::String(format!(
                    "{}/{}",
                    text_of("configName"),
                    item.get("displayPart").and_then(Value::as_str).unwrap_or("")
                )),
            );
            if steering {
                entry.insert("steersTurns".to_string(), Value::Bool(true));
            }
            out.push(Value::Object(entry));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("routedModels") {
        return ca_op_routed_models(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("withWorkspaceOnlyHint") {
        return ca_op_workspace_hint(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("forChild") {
        return ca_op_for_child(&request);
    }
    if record.get("op").and_then(Value::as_str) != Some("isDeniedWrite") {
        return Err("invalidRequest".to_string());
    }
    let message = record.get("message").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert("denied".to_string(), Value::Bool(is_denied_write(message)));
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_custom_acp_agents_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_custom_acp_agents_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
