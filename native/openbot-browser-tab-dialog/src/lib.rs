use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

const AGENT_NOTE: &str =
    "The page opened a dialog. Answer it with handle_dialog. Do not repeat the action: its input reached the page.";
const PERSON_NOTE: &str =
    "The page opened a dialog that only a person can answer. Ask the user to answer it, then read the tab again.";

fn dialog_result(tab_id: &str, agent: bool, id: Option<&str>, dialog_type: &str, message: &str) -> Value {
    let mut dialog = Map::new();
    if agent {
        dialog.insert(
            "id".to_string(),
            Value::String(id.unwrap_or_default().to_string()),
        );
    }
    dialog.insert("type".to_string(), Value::String(dialog_type.to_string()));
    dialog.insert("message".to_string(), Value::String(message.to_string()));
    let mut out = Map::new();
    out.insert("tabId".to_string(), Value::String(tab_id.to_string()));
    out.insert("dialog".to_string(), Value::Object(dialog));
    out.insert(
        "note".to_string(),
        Value::String(if agent { AGENT_NOTE } else { PERSON_NOTE }.to_string()),
    );
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "dialogTabResult" => {
            let tab_id = field_str(&request, "tabId").ok_or_else(|| "invalidRequest".to_string())?;
            let agent = request.get("agent").and_then(Value::as_bool).unwrap_or(false);
            let id = request.get("id").and_then(Value::as_str);
            let dialog_type = field_str(&request, "dialogType").ok_or_else(|| "invalidRequest".to_string())?;
            let message = field_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(dialog_result(tab_id, agent, id, dialog_type, message))
        }
        "dialogNote" => {
            let agent = request.get("agent").and_then(Value::as_bool).unwrap_or(false);
            value_result(Value::String(
                if agent { AGENT_NOTE } else { PERSON_NOTE }.to_string(),
            ))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_tab_dialog_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_tab_dialog_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
