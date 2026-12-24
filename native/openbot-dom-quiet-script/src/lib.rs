use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn json_string(text: &str) -> String {
    serde_json::to_string(&Value::String(text.to_string())).unwrap_or_else(|_| "\"\"".to_string())
}

fn number_text(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 9.007_199_254_740_992e15 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn dom_quiet_script(mode: &str, deadline_ms: f64, floor_ms: f64, watch_key: &str, max_scanned: f64, lifetime_ms: f64, quiet_ms: f64) -> Value {
    let template = DOM_QUIET_TEMPLATE.strip_suffix('\n').unwrap_or(DOM_QUIET_TEMPLATE);
    let text = template
        .replace("__WATCH_KEY__", &json_string(watch_key))
        .replace("__MAX_SCANNED__", &number_text(max_scanned))
        .replace("__LIFETIME__", &number_text(lifetime_ms))
        .replace("__MODE__", &json_string(mode))
        .replace("__QUIET_MS__", &number_text(quiet_ms))
        .replace("__FLOOR_MS__", &number_text(floor_ms))
        .replace("__DEADLINE_MS__", &number_text(deadline_ms));
    Value::String(text)
}

const DOM_QUIET_TEMPLATE: &str = include_str!("dom_quiet_template.txt");

fn shortcut_letter(key: &str, code: &str) -> String {
    if key.len() == 1 && key.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return key.to_lowercase();
    }
    if code.len() == 4 && code.starts_with("Key") && code[3..].chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return code[3..].to_lowercase();
    }
    String::new()
}

fn nth_missing(described: &str, matches: i64) -> String {
    format!(
        "{described} has no match at that index: it matches {matches} element{}, and nth counts from 0.",
        if matches == 1 { "" } else { "s" }
    )
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "domQuietScriptAll" => {
            let mode = request
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let deadline_ms = request
                .get("deadlineMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let floor_ms = request
                .get("floorMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let watch_key = request
                .get("watchKey")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_scanned = request
                .get("maxScanned")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let lifetime_ms = request
                .get("lifetimeMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let quiet_ms = request
                .get("quietMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(dom_quiet_script(mode, deadline_ms, floor_ms, watch_key, max_scanned, lifetime_ms, quiet_ms))
        }
        "shortcutLetterAll" => {
            let key = request
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let code = request
                .get("code")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(Value::String(shortcut_letter(key, code)))
        }
        "nthMissingAll" => {
            let described = request
                .get("described")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let matches = request
                .get("matches")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(Value::String(nth_missing(described, matches)))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_dom_quiet_script_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_dom_quiet_script_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
