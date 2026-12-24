use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn public_notes(state: Option<&Value>, secret: bool) -> Result<Value, String> {
    if secret {
        return Ok(Value::Null);
    }
    let Some(state) = state.filter(|value| !value.is_null()) else {
        return Ok(Value::Null);
    };
    let picking = state
        .get("picking")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let notes = state.get("notes").cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let Some(items) = notes.as_array() else {
        return Err("invalidRequest".to_string());
    };
    if !picking && items.is_empty() {
        return Ok(Value::Null);
    }
    let mut out = Map::new();
    out.insert("picking".to_string(), Value::Bool(picking));
    out.insert("notes".to_string(), notes);
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "publicElementNotesState" => {
            let state = request.get("state");
            let secret = request.get("secret").and_then(Value::as_bool).unwrap_or(false);
            value_result(public_notes(state, secret)?)
        }
        "restoredTitle" => {
            let pending = request.get("pending").and_then(Value::as_bool).unwrap_or(false);
            let sleeping = request.get("sleepingTitle").and_then(Value::as_str);
            let hostname = request.get("hostname").and_then(Value::as_str);
            text_result(restored_title(pending, sleeping, hostname))
        }
        "currentTabUrl" => {
            let current = request
                .get("currentUrl")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let requested = request
                .get("requestedUrl")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let persistable = request.get("persistable").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            let chosen = if persistable { current } else { requested };
            result.insert("value".to_string(), Value::String(chosen.to_string()));
            Ok(Value::Object(result))
        }
        "hasHistoryEntry" => {
            let can_go = request.get("canGo").and_then(Value::as_bool).unwrap_or(false);
            let url = request.get("url").and_then(Value::as_str).unwrap_or("");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(can_go && !url.is_empty()));
            Ok(Value::Object(result))
        }
        "tabTitle" => {
            let secret = request.get("secret").and_then(Value::as_bool).unwrap_or(false);
            let restored = request.get("restored").and_then(Value::as_str);
            let scrubbed = request.get("scrubbed").and_then(Value::as_str).unwrap_or("");
            let title = if secret {
                "Secure authentication".to_string()
            } else if let Some(text) = restored.filter(|value| !value.is_empty()) {
                text.to_string()
            } else if !scrubbed.is_empty() {
                scrubbed.to_string()
            } else {
                "New tab".to_string()
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(title));
            Ok(Value::Object(result))
        }
        "elementNotesCount" => {
            let notes = request
                .get("notes")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(notes.len() as i64));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_host_tab_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_host_tab_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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

fn text_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    let stored = match value {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("value".to_string(), stored);
    Ok(Value::Object(result))
}

fn restored_title(pending: bool, sleeping: Option<&str>, hostname: Option<&str>) -> Option<String> {
    if !pending {
        return None;
    }
    if let Some(title) = sleeping.filter(|value| !value.is_empty()) {
        return Some(title.to_string());
    }
    hostname
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string())
}
