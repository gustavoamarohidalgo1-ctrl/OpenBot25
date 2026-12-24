use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
fn bs_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}
fn bs_is_reference_error(text: &str, names: &[&str]) -> bool {
    let Some(rest) = text.strip_prefix("ReferenceError: ") else {
        return false;
    };
    let rest = rest.strip_prefix('\'').unwrap_or(rest);
    for name in names {
        if let Some(after) = rest.strip_prefix(name) {
            let after = after.strip_prefix('\'').unwrap_or(after);
            if after.starts_with(" is not defined") {
                return true;
            }
        }
    }
    false
}







fn bs_op_error_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let opt_text = |key: &str| record.get(key).and_then(Value::as_str).map(|text| text.to_string());
    let text = match (opt_text("nameText"), opt_text("messageText")) {
        (Some(name), Some(message)) => format!("{name}: {message}"),
        _ => opt_text("plainText").unwrap_or_default(),
    };
    let page_names = [
        "document",
        "window",
        "navigator",
        "localStorage",
        "sessionStorage",
        "fetch",
        "page",
        "browser",
        "$",
        "$$",
    ];
    let snake_names = ["wait_for", "select_option", "set_checked"];
    let hint = if bs_is_reference_error(&text, &page_names) {
        opt_text("pageHint").unwrap_or_default()
    } else if bs_is_reference_error(&text, &snake_names) {
        opt_text("snakeHint").unwrap_or_default()
    } else {
        String::new()
    };
    let combined = format!("{text}{hint}");
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let units: Vec<u16> = combined.encode_utf16().collect();
    let sliced = String::from_utf16_lossy(&units[..limit.min(units.len())]).to_string();
    bs_value_result(Value::String(sliced))
}

fn bs_op_script_url(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let fields = record.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let text_of = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = Map::new();
    out.insert("href".to_string(), Value::String(text_of("href")));
    out.insert("origin".to_string(), Value::String(text_of("origin")));
    out.insert("protocol".to_string(), Value::String(text_of("protocol")));
    out.insert("username".to_string(), Value::String(text_of("username")));
    out.insert("password".to_string(), Value::String(text_of("password")));
    out.insert("host".to_string(), Value::String(text_of("host")));
    out.insert("hostname".to_string(), Value::String(text_of("hostname")));
    out.insert("port".to_string(), Value::String(text_of("port")));
    out.insert("pathname".to_string(), Value::String(text_of("pathname")));
    out.insert("search".to_string(), Value::String(text_of("search")));
    out.insert("hash".to_string(), Value::String(text_of("hash")));
    let serialized = serde_json::to_string(&Value::Object(out)).map_err(|_| "invalidRequest".to_string())?;
    bs_value_result(Value::String(serialized))
}

fn bs_op_advance_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let state_type = record.get("stateType").and_then(Value::as_str).unwrap_or("");
    let code = if flag("jobsErrorPresent") {
        "rejectedJobs"
    } else if !flag("promisePresent") {
        "stuck"
    } else if state_type == "fulfilled" {
        "fulfilled"
    } else if state_type == "rejected" {
        "rejectedState"
    } else {
        "pending"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "advanceDecision" => bs_op_advance_decision(&request),
        "scriptUrl" => bs_op_script_url(&request),
        "errorText" => bs_op_error_text(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_script_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_script_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
