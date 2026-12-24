use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

mod template;

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn slice_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn bounded(value: Option<&Value>, limit: usize) -> String {
    match value.and_then(Value::as_str) {
        Some(text) => slice_chars(text, limit),
        None => String::new(),
    }
}

fn limit_value(limits: &Map<String, Value>, key: &str) -> Result<usize, String> {
    let number = limits
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    usize::try_from(number).map_err(|_| "invalidRequest".to_string())
}

fn decode_events(value: &Value, limits: &Map<String, Value>) -> Result<Option<Vec<Value>>, String> {
    let Some(entries) = value.as_array() else {
        return Ok(None);
    };
    let text_limit = limit_value(limits, "text")?;
    let label_limit = limit_value(limits, "label")?;
    let selector_limit = limit_value(limits, "selector")?;
    let html_limit = limit_value(limits, "html")?;
    let element_text_limit = limit_value(limits, "elementText")?;
    let source_limit = limit_value(limits, "source")?;
    let mut events: Vec<Value> = Vec::new();
    for entry in entries.iter().take(100) {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let kind = match entry.get("kind").and_then(Value::as_str) {
            Some(kind) => kind,
            None => continue,
        };
        match kind {
            "stop" => {
                let mut event = Map::new();
                event.insert("kind".to_string(), Value::String("stop".to_string()));
                events.push(Value::Object(event));
            }
            "remove" => {
                if let Some(id) = entry
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| valid_id(id))
                {
                    let mut event = Map::new();
                    event.insert("kind".to_string(), Value::String("remove".to_string()));
                    event.insert("id".to_string(), Value::String(id.to_string()));
                    events.push(Value::Object(event));
                }
            }
            "save" => {
                let Some(note) = entry.get("note").and_then(Value::as_object) else {
                    continue;
                };
                let Some(id) = note
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| valid_id(id))
                else {
                    continue;
                };
                let Some(text) = note.get("text").and_then(Value::as_str) else {
                    continue;
                };
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Some(selector) = note.get("selector").and_then(Value::as_str) else {
                    continue;
                };
                let mut decoded_note = Map::new();
                decoded_note.insert("id".to_string(), Value::String(id.to_string()));
                decoded_note.insert(
                    "text".to_string(),
                    Value::String(slice_chars(trimmed, text_limit)),
                );
                decoded_note.insert(
                    "label".to_string(),
                    Value::String(bounded(note.get("label"), label_limit)),
                );
                decoded_note.insert(
                    "selector".to_string(),
                    Value::String(slice_chars(selector, selector_limit)),
                );
                decoded_note.insert(
                    "html".to_string(),
                    Value::String(bounded(note.get("html"), html_limit)),
                );
                decoded_note.insert(
                    "elementText".to_string(),
                    Value::String(bounded(note.get("elementText"), element_text_limit)),
                );
                decoded_note.insert(
                    "source".to_string(),
                    Value::String(bounded(note.get("source"), source_limit)),
                );
                let mut event = Map::new();
                event.insert("kind".to_string(), Value::String("save".to_string()));
                event.insert("note".to_string(), Value::Object(decoded_note));
                events.push(Value::Object(event));
            }
            _ => {}
        }
    }
    Ok(Some(events))
}

fn picker_pins(pins: &Value) -> Result<String, String> {
    let json = serde_json::to_string(pins).map_err(|_| "invalidRequest".to_string())?;
    Ok(format!("globalThis.__openbotPicker?.setPins({json})"))
}

fn picker_open(id: &str) -> Result<String, String> {
    let json = serde_json::to_string(&Value::String(id.to_string()))
        .map_err(|_| "invalidRequest".to_string())?;
    Ok(format!("globalThis.__openbotPicker?.open({json})"))
}

fn run(request: Value) -> Result<Value, String> {
    if request.get("op").and_then(Value::as_str) != Some("decodePickerEvents") {
        return run_scripts(request);
    }
    let limits = request
        .get("limits")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let value = request
        .get("value")
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert(
        "events".to_string(),
        decode_events(value, limits)?.map_or(Value::Null, Value::Array),
    );
    Ok(Value::Object(result))
}

fn picker_script(
    labels: &Value,
    pins: &Value,
    limits: &Value,
    style: &Value,
    icons: &Value,
    global_name: &str,
    wait_ms: &str,
) -> Result<String, String> {
    let render =
        |value: &Value| serde_json::to_string(value).map_err(|_| "invalidRequest".to_string());
    Ok(template::picker_script_template()?
        .replace("\0LABELS\0", &render(labels)?)
        .replace("\0PINS\0", &render(pins)?)
        .replace("\0LIMITS\0", &render(limits)?)
        .replace("\0GLOBAL\0", global_name)
        .replace("\0STYLE\0", &render(style)?)
        .replace("\0ICONS\0", &render(icons)?)
        .replace("\0WAITMS\0", wait_ms))
}

fn run_scripts(request: Value) -> Result<Value, String> {
    let record = request
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let op = record
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "pickerPins" => {
            let pins = record
                .get("pins")
                .ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("script".to_string(), Value::String(picker_pins(pins)?));
        }
        "pickerScript" => {
            let labels = record
                .get("labels")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let pins = record
                .get("pins")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limits = record
                .get("limits")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let style = record
                .get("style")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let icons = record
                .get("icons")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let global_name = record
                .get("globalName")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let wait_ms = record
                .get("waitMs")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            result.insert(
                "script".to_string(),
                Value::String(picker_script(
                    labels,
                    pins,
                    limits,
                    style,
                    icons,
                    global_name,
                    wait_ms,
                )?),
            );
        }
        "pickerOpen" => {
            let id = record
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("script".to_string(), Value::String(picker_open(id)?));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_element_picker_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_browser_element_picker_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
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
