use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}




fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}



fn ai_op_server_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).map(|text| text.to_string());
    let mut result = Map::new();
    if record.get("isRecord") != Some(&Value::Bool(true)) {
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let chosen = if record.get("detailsIsString") == Some(&Value::Bool(true)) {
        text_of("details")
    } else {
        text_of("message")
    };
    result.insert(
        "value".to_string(),
        chosen.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn ai_op_google_chooser(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let prompts: Vec<String> = record
        .get("prompts")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let chooser = text_of("chooser");
    let silent = text_of("silent");
    let value = if prompts.iter().any(|prompt| prompt == &chooser || prompt == &silent) {
        text_of("href")
    } else {
        text_of("cleaned")
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn ai_op_delegated_result(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut result = Map::new();
    if record.get("isRecord") == Some(&Value::Bool(true)) {
        result.insert("value".to_string(), record.get("meta").cloned().unwrap_or(Value::Null));
    } else {
        result.insert("value".to_string(), Value::Null);
    }
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "withGoogleAccountChooser" => ai_op_google_chooser(&request),
        "delegatedResult" => ai_op_delegated_result(&request),
        "serverText" => ai_op_server_text(&request),
        "googleSignIn" => {
            let on_host = field_bool(&request, "onHost").ok_or_else(|| "invalidRequest".to_string())?;
            let platform = field_str(&request, "platform").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(on_host || platform != "win32")
        }
        "devinRelayed" => {
            let platform = field_str(&request, "platform").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(platform == "linux")
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_sign_in_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_sign_in_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
