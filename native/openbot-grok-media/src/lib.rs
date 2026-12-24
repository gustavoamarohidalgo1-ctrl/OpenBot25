use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn js_trim(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &text[start..end]
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn record_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn get_string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    match record_get(value, key) {
        Some(Value::String(text)) => Some(text.as_str()),
        _ => None,
    }
}

fn get_record<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match record_get(value, key) {
        Some(record @ Value::Object(_)) => Some(record),
        _ => None,
    }
}

fn tool_kind(update: &Value) -> Option<&'static str> {
    let meta_name = match get_record(update, "_meta") {
        Some(meta) => match get_record(meta, "x.ai/tool") {
            Some(tool) => get_string(tool, "name"),
            None => None,
        },
        None => None,
    };
    let tool = meta_name.or_else(|| get_string(update, "title"));
    match tool {
        Some("image_gen") | Some("image_edit") => Some("image"),
        Some("image_to_video") | Some("reference_to_video") => Some("video"),
        _ => None,
    }
}

fn media_kind(update: &Value) -> Option<&'static str> {
    if let Some(kind) = tool_kind(update) {
        return Some(kind);
    }
    for key in ["rawOutput", "rawInput"] {
        let Some(value) = record_get(update, key) else {
            continue;
        };
        let output_type = get_string(value, "type").or_else(|| get_string(value, "variant"));
        match output_type {
            Some("ImageGen") | Some("ImageEdit") => return Some("image"),
            Some("ImageToVideo") | Some("ReferenceToVideo") => return Some("video"),
            _ => {}
        }
    }
    None
}

fn content_text(content: &Value) -> Option<String> {
    let Value::Array(blocks) = content else {
        return None;
    };
    let mut texts: Vec<&str> = Vec::new();
    for block in blocks {
        let inner = match get_record(block, "content") {
            Some(nested) => nested,
            None => block,
        };
        if get_string(inner, "type") == Some("text")
            && let Some(text) = get_string(inner, "text")
        {
            texts.push(text);
        }
    }
    let joined = texts.join("\n");
    let trimmed = js_trim(&joined);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "toolKind" => {
            let update = request.get("update").cloned().unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                tool_kind(&update).map_or(Value::Null, |kind| Value::String(kind.to_string())),
            );
            Ok(Value::Object(result))
        }
        "mediaKind" => {
            let update = request.get("update").cloned().unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                media_kind(&update).map_or(Value::Null, |kind| Value::String(kind.to_string())),
            );
            Ok(Value::Object(result))
        }
        "contentText" => {
            let content = request.get("content").cloned().unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                content_text(&content).map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "mediaItem" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
            let status_raw = field_str(&request, "status").ok_or_else(|| "invalidRequest".to_string())?;
            let path = match request.get("path") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let prompt = match request.get("prompt") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let aspect_input = match request.get("aspectInput") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let resolution_name = match request.get("resolutionName") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let duration = request.get("duration").and_then(Value::as_f64).filter(|value| *value > 0.0);
            let error_text = match request.get("error") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let status = match status_raw {
                "completed" => "completed",
                "failed" => "failed",
                _ => "in_progress",
            };
            let path_present = path.as_ref().is_some_and(|text| !text.is_empty());
            let error_final: Option<String> = if status == "failed" || (status == "completed" && !path_present) {
                error_text.filter(|text| !text.is_empty())
            } else {
                None
            };
            let final_status = if error_final.is_some() && status == "completed" {
                "failed"
            } else {
                status
            };
            let ratio = match aspect_input.as_deref() {
                Some("1:1") => Some("square"),
                Some("16:9") | Some("3:2") | Some("4:3") => Some("landscape"),
                Some("9:16") | Some("2:3") | Some("3:4") => Some("portrait"),
                _ => None,
            };
            let resolution = resolution_name.filter(|text| !text.is_empty() && text.chars().count() <= 40);
            let mut item = Map::new();
            item.insert("id".to_string(), Value::String(id.to_string()));
            item.insert(
                "type".to_string(),
                Value::String(if kind == "video" { "videoGeneration" } else { "imageGeneration" }.to_string()),
            );
            item.insert("status".to_string(), Value::String(final_status.to_string()));
            if let Some(prompt_text) = prompt.filter(|text| !text.is_empty()) {
                item.insert("prompt".to_string(), Value::String(prompt_text));
            }
            if let Some(ratio_text) = ratio {
                item.insert("aspect_ratio".to_string(), Value::String(ratio_text.to_string()));
            }
            if kind == "video"
                && let Some(resolution_text) = resolution
            {
                item.insert("resolution".to_string(), Value::String(resolution_text));
            }
            if kind == "video"
                && let Some(duration_value) = duration
                && let Some(number) = serde_json::Number::from_f64(duration_value)
            {
                item.insert("duration".to_string(), Value::Number(number));
            }
            if let Some(path_text) = path.filter(|text| !text.is_empty()) {
                item.insert("saved_path".to_string(), Value::String(path_text));
            }
            if let Some(error_value) = error_final {
                item.insert("error".to_string(), Value::String(error_value));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(item));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_grok_media_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_grok_media_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
