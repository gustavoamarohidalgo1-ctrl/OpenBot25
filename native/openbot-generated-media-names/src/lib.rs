use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn extension_of(path: &str, allowed: &[&str], fallback: &str) -> String {
    let lowered = path.to_lowercase();
    for candidate in allowed {
        let suffix = format!(".{candidate}");
        if lowered.ends_with(&suffix) {
            return candidate.to_string();
        }
    }
    let mut chars = lowered.chars().rev();
    let mut extension = String::new();
    let mut seen_dot = false;
    for character in chars.by_ref() {
        if character == '.' {
            seen_dot = true;
            break;
        }
        if !character.is_ascii_alphanumeric() {
            break;
        }
        extension.push(character);
    }
    let _ = (seen_dot, extension);
    fallback.to_string()
}

fn image_name(path: &str) -> String {
    let extension = extension_of(path, &["png", "jpeg", "jpg", "webp", "gif", "avif"], "png");
    let normalized = if extension == "jpg" { "jpg" } else { &extension };
    format!("generated-image.{normalized}")
}

fn video_words(prompt: &str) -> Vec<String> {
    let lowered: String = prompt.chars().flat_map(|character| character.to_lowercase()).collect();
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in lowered.chars() {
        if character.is_alphanumeric() {
            current.push(character);
        } else if !current.is_empty() {
            words.push(current.clone());
            current.clear();
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn video_name(path: &str, prompt: &str) -> String {
    let extension = extension_of(path, &["mp4", "webm", "mov"], "mp4");
    let words = video_words(prompt);
    let mut stem = words.iter().take(6).cloned().collect::<Vec<String>>().join("-");
    stem = stem.chars().take(48).collect();
    while stem.ends_with('-') {
        stem.pop();
    }
    let base = if stem.is_empty() { "generated-video" } else { &stem };
    format!("{base}.{extension}")
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "generatedImageNameAll" => {
            let path = request
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(image_name(path))
        }
        "generatedVideoNameAll" => {
            let path = request
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let prompt = request.get("prompt").and_then(Value::as_str).unwrap_or("");
            string_result(video_name(path, prompt))
        }
        "imageExtensionOf" => {
            let path = request
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(extension_of(path, &["png", "jpeg", "jpg", "webp", "gif", "avif"], "png"))
        }
        "videoExtensionOf" => {
            let path = request
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(extension_of(path, &["mp4", "webm", "mov"], "mp4"))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_generated_media_names_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_generated_media_names_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
