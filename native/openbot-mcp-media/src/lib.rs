use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const REASON_LIMIT: usize = 300;

fn media_reason(value: &str) -> Option<String> {
    let collapsed = value.split_whitespace().collect::<Vec<&str>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    if collapsed.encode_utf16().count() <= REASON_LIMIT {
        return Some(collapsed);
    }
    let mut utf16_used = 0usize;
    let mut byte_end = 0usize;
    for (byte_index, character) in collapsed.char_indices() {
        let len16 = character.len_utf16();
        if utf16_used + len16 > REASON_LIMIT - 1 {
            break;
        }
        utf16_used += len16;
        byte_end = byte_index + character.len_utf8();
    }
    let mut out = collapsed[..byte_end].to_string();
    out.push('…');
    Some(out)
}

fn is_https(value: &str) -> bool {
    let Some(separator) = value.find("://") else {
        return false;
    };
    if !value[..separator].eq_ignore_ascii_case("https") {
        return false;
    }
    let rest = &value[separator + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let hostport = match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            let (username, password) = match userinfo.split_once(':') {
                Some((user, pass)) => (user, pass),
                None => (userinfo, ""),
            };
            if !username.is_empty() || !password.is_empty() {
                return false;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    if hostport.is_empty() {
        return false;
    }
    let host = match hostport.rfind(':') {
        Some(colon) => {
            let port = &hostport[colon + 1..];
            if !port.is_empty() {
                if !port.bytes().all(|byte| byte.is_ascii_digit()) {
                    return false;
                }
                match port.parse::<u64>() {
                    Ok(parsed) if parsed <= 65_535 => {}
                    _ => return false,
                }
            }
            &hostport[..colon]
        }
        None => hostport,
    };
    !host.is_empty()
}

fn picture_extension(mime_type: &str) -> String {
    let known = match mime_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "audio/mp4" | "audio/x-m4a" => Some("m4a"),
        "audio/ogg" => Some("ogg"),
        _ => None,
    };
    match known {
        Some(value) => value.to_string(),
        None => mime_type.split('/').nth(1).unwrap_or("png").to_string(),
    }
}


fn download_mime_for_header(header: &str, kind: &str) -> (String, String) {
    let normalized = header
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let (mime_type, extension) = match normalized.as_str() {
        "image/png" => ("image/png", "png"),
        "image/jpeg" => ("image/jpeg", "jpg"),
        "image/webp" => ("image/webp", "webp"),
        "video/mp4" => ("video/mp4", "mp4"),
        "video/webm" => ("video/webm", "webm"),
        "video/quicktime" => ("video/quicktime", "mov"),
        _ => {
            if kind == "video" {
                ("video/mp4", "mp4")
            } else {
                ("image/png", "png")
            }
        }
    };
    (mime_type.to_string(), extension.to_string())
}

fn media_input_kind(mime_type: &str, takes_clip: bool) -> &'static str {
    if takes_clip {
        if mime_type.starts_with("video/") || mime_type.starts_with("audio/") {
            "ok"
        } else {
            "notClip"
        }
    } else if mime_type.starts_with("image/") {
        "ok"
    } else {
        "notImage"
    }
}

fn tool_value_reason(reason: Option<&Value>) -> Result<String, String> {
    let Some(Value::String(text)) = reason else {
        return Err("invalidRequest".to_string());
    };
    if text.contains('\u{FEFF}') {
        return Err("invalidRequest".to_string());
    }
    if text.encode_utf16().count() > 300 && text.chars().any(|c| (c as u32) > 0xFFFF) {
        return Err("invalidRequest".to_string());
    }
    Ok(media_reason(text).unwrap_or_default())
}

fn tool_value_build(record: &Map<String, Value>) -> Result<Value, String> {
    let result = record.get("result");
    let Some(result) = result.filter(|value| value.is_object()) else {
        let mut out = Map::new();
        out.insert(
            "value".to_string(),
            Value::String("{\"error\":null,\"value\":null}".to_string()),
        );
        return Ok(Value::Object(out));
    };
    let text: Option<String> = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|content| {
            content.iter().find_map(|block| {
                let block = block.as_object()?;
                if block.get("type").and_then(Value::as_str) == Some("text") {
                    block.get("text").and_then(Value::as_str).map(str::to_string)
                } else {
                    None
                }
            })
        });
    let parsed: Option<Value> = match result.get("structuredContent") {
        Some(value) if value.is_object() => Some(value.clone()),
        _ => text
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .filter(|value| value.is_object()),
    };
    let is_error = result.get("isError").and_then(Value::as_bool) == Some(true);
    let out_value = if is_error {
        let parsed_record = parsed.as_ref().and_then(Value::as_object);
        let has_field = |key: &str| parsed_record.is_some_and(|record| record.contains_key(key));
        let source: i64 = if parsed.is_some() {
            if has_field("error_hint") {
                0
            } else if has_field("message") {
                1
            } else if has_field("error") {
                2
            } else if text.is_some() {
                3
            } else {
                -1
            }
        } else if text.is_some() {
            3
        } else {
            -1
        };
        let sources: [Option<Value>; 4] = [
            parsed_record.and_then(|record| record.get("error_hint")).cloned(),
            parsed_record.and_then(|record| record.get("message")).cloned(),
            parsed_record.and_then(|record| record.get("error")).cloned(),
            text.as_ref().map(|value| Value::String(value.clone())),
        ];
        let reason = if source >= 0 {
            sources[source as usize].as_ref()
        } else {
            None
        };
        let error_text = tool_value_reason(reason)?;
        serde_json::json!({"value": Value::Null, "error": error_text})
    } else {
        serde_json::json!({"value": parsed.unwrap_or(Value::Null), "error": Value::Null})
    };
    let mut result_map = Map::new();
    result_map.insert("value".to_string(), Value::String(out_value.to_string()));
    Ok(Value::Object(result_map))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "mediaReason" => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("reason".to_string(), media_reason(text).map_or(Value::Null, Value::String));
        }
        "mediaText" => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert(
                "text".to_string(),
                if text.is_empty() { Value::Null } else { Value::String(text.to_string()) },
            );
        }
        "isHttps" => {
            let value = record.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("https".to_string(), Value::Bool(is_https(value)));
        }
        "pictureExtension" => {
            let mime_type = record.get("mimeType").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("extension".to_string(), Value::String(picture_extension(mime_type)));
        }
        "creditCount" => {
            let value = record.get("value").and_then(Value::as_f64).ok_or_else(|| "invalidRequest".to_string())?;
            let count = if value.is_finite() && value >= 0.0 {
                serde_json::Number::from_f64(value.floor()).map_or(Value::Null, Value::Number)
            } else {
                Value::Null
            };
            result.insert("count".to_string(), count);
        }
        "toolValueKind" => {
            let is_record = record.get("isRecord").and_then(Value::as_bool).unwrap_or(false);
            let is_error = record.get("isError").and_then(Value::as_bool).unwrap_or(false);
            let has_parsed = record.get("hasParsed").and_then(Value::as_bool).unwrap_or(false);
            let has_text = record.get("hasText").and_then(Value::as_bool).unwrap_or(false);
            if !is_record {
                result.insert("kind".to_string(), Value::String("none".to_string()));
                result.insert("reasonSource".to_string(), Value::from(-1));
            } else if is_error {
                let source = if has_parsed {
                    if record.get("hasErrorHint").and_then(Value::as_bool) == Some(true) {
                        0
                    } else if record.get("hasMessage").and_then(Value::as_bool) == Some(true) {
                        1
                    } else if record.get("hasErrorField").and_then(Value::as_bool) == Some(true) {
                        2
                    } else if has_text {
                        3
                    } else {
                        -1
                    }
                } else if has_text {
                    3
                } else {
                    -1
                };
                result.insert("kind".to_string(), Value::String("error".to_string()));
                result.insert("reasonSource".to_string(), Value::from(source));
            } else {
                result.insert("kind".to_string(), Value::String("value".to_string()));
                result.insert("reasonSource".to_string(), Value::from(-1));
            }
        }
        "toolValueBuild" => {
            let value = tool_value_build(record)?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "downloadMime" => {
            let header = record.get("header").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let kind = record.get("kind").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let extension = record.get("extension").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let mime_type = if !header.is_empty() {
                header.to_string()
            } else if kind == "video" {
                "video/mp4".to_string()
            } else {
                "image/png".to_string()
            };
            let final_extension = if extension.is_empty() {
                if kind == "video" { "mp4" } else { "png" }
            } else {
                extension
            };
            result.insert("mimeType".to_string(), Value::String(mime_type));
            result.insert("extension".to_string(), Value::String(final_extension.to_string()));
        }
        "downloadMimeForHeader" => {
            let header = record.get("header").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let kind = record.get("kind").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let (mime_type, extension) = download_mime_for_header(header, kind);
            result.insert("mimeType".to_string(), Value::String(mime_type));
            result.insert("extension".to_string(), Value::String(extension));
        }
        "mediaInputKind" => {
            let mime_type = record.get("mimeType").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let takes_clip = record.get("takesClip").and_then(Value::as_bool).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("kind".to_string(), Value::String(media_input_kind(mime_type, takes_clip).to_string()));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_media_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_media_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
