use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn sf_op_saves_file(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = record.get("parseOk") == Some(&Value::Bool(true))
        && record.get("tool").and_then(Value::as_str) == Some("screenshot")
        && record.get("saveTrue") == Some(&Value::Bool(true));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "savesFile" => sf_op_saves_file(&request),
        "imageData" => {
            let items = request.get("items").and_then(Value::as_array).ok_or_else(invalid)?;
            let image_url = items.iter().find_map(|item| {
                if item.get("type").and_then(Value::as_str) == Some("inputImage") {
                    item.get("imageUrl").and_then(Value::as_str)
                } else {
                    None
                }
            });
            let found = image_url.and_then(|url| {
                let rest = url.strip_prefix("data:image/")?;
                let (extension, data) = rest.split_once(";base64,")?;
                if extension == "png" || extension == "jpeg" {
                    let mut result = Map::new();
                    result.insert("extension".to_string(), Value::String(extension.to_string()));
                    result.insert("data".to_string(), Value::String(data.to_string()));
                    Some(Value::Object(result))
                } else {
                    None
                }
            });
            let mut result = Map::new();
            result.insert("image".to_string(), found.unwrap_or(Value::Null));
            Ok(Value::Object(result))
        }
        "fileName" => {
            let iso_dash = request.get("isoDash").and_then(Value::as_str).ok_or_else(invalid)?;
            let uuid8 = request.get("uuid8").and_then(Value::as_str).ok_or_else(invalid)?;
            let extension = request.get("extension").and_then(Value::as_str).ok_or_else(invalid)?;
            let ext = if extension == "jpeg" { "jpg" } else { "png" };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(format!("screenshot-{iso_dash}-{uuid8}.{ext}")),
            );
            Ok(Value::Object(result))
        }
        "withNoteItems" => {
            let text = request.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            let items = request.get("items").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut note = Map::new();
            note.insert("type".to_string(), Value::String("inputText".to_string()));
            note.insert("text".to_string(), Value::String(text.to_string()));
            let mut out: Vec<Value> = vec![Value::Object(note)];
            out.extend(items.iter().cloned());
            let mut result = Map::new();
            result.insert("items".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        "savedNote" => {
            let path = request.get("path").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(format!(
                    "Saved as {path}. To show it to the user, pass this path to openbot.attach_files_to_response."
                )),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_screenshot_file_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_screenshot_file_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
