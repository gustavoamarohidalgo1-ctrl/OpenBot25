use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_or_null_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    let stored = match value {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("value".to_string(), stored);
    Ok(Value::Object(result))
}

fn usage_activity(kind: Option<&str>) -> &'static str {
    match kind {
        Some("command") => "running",
        Some("file_change") => "editing",
        Some("file_read") => "reading",
        Some("web_search") => "searching",
        Some("web_fetch") => "browsing",
        Some("mcp") => "working",
        Some("image_generation") => "editing",
        Some("video_generation") => "editing",
        Some("subagent") => "delegating",
        _ => "working",
    }
}

fn activity_kind(
    is_tool: bool,
    completed: bool,
    has_browser: bool,
    open_bot: Option<&str>,
    reading_tools: &[String],
    usage_kind: Option<&str>,
) -> Option<String> {
    if !is_tool {
        return None;
    }
    if completed {
        return Some("reviewing".to_string());
    }
    if has_browser {
        return Some("browsing".to_string());
    }
    if open_bot == Some("send_message") {
        return Some("delegating".to_string());
    }
    if open_bot == Some("web_search") {
        return Some("searching".to_string());
    }
    let open_bot_name = open_bot.unwrap_or("");
    if reading_tools.iter().any(|tool| tool == open_bot_name) {
        return Some("reading".to_string());
    }
    Some(usage_activity(usage_kind).to_string())
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "toolActivityKind" => {
            let is_tool = request.get("isToolItem").and_then(Value::as_bool).unwrap_or(false);
            let completed = request.get("completed").and_then(Value::as_bool).unwrap_or(false);
            let has_browser = request.get("hasBrowser").and_then(Value::as_bool).unwrap_or(false);
            let open_bot = request.get("openBot").and_then(Value::as_str);
            let usage_kind = request.get("usageKind").and_then(Value::as_str);
            let reading_value = request
                .get("readingTools")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut reading_tools: Vec<String> = Vec::new();
            for item in reading_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                reading_tools.push(text.to_string());
            }
            string_or_null_result(activity_kind(
                is_tool,
                completed,
                has_browser,
                open_bot,
                &reading_tools,
                usage_kind,
            ))
        }
        "usageActivity" => {
            let usage_kind = request.get("usageKind").and_then(Value::as_str);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(usage_activity(usage_kind).to_string()),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_activity_kind_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tool_activity_kind_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
