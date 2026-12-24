use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}


fn aspect_ratio(value: Option<&str>) -> String {
    match value {
        Some("square") => "square".to_string(),
        Some("portrait") => "portrait".to_string(),
        Some("landscape") => "landscape".to_string(),
        _ => String::new(),
    }
}

fn media_kind(item_type: Option<&str>, has_image: bool, has_video: bool) -> &'static str {
    if item_type == Some("image_generation") && has_image {
        return "image";
    }
    if item_type == Some("video_generation") && has_video {
        return "video";
    }
    ""
}

fn interrupted_kind(kind: &str) -> &'static str {
    if kind == "video" {
        "video"
    } else {
        "image"
    }
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "aspectRatio" => {
            let value = field_opt_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(aspect_ratio(value))
        }
        "mediaKind" => {
            let item_type = field_opt_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            let has_image = field_bool(&request, "hasImage").ok_or_else(|| "invalidRequest".to_string())?;
            let has_video = field_bool(&request, "hasVideo").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(media_kind(item_type, has_image, has_video).to_string())
        }
        "interruptedKind" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(interrupted_kind(kind).to_string())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_generated_media_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_generated_media_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
