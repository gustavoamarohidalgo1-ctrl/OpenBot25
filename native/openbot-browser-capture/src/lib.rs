use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "signInPageByOpenBot" => {
            let on_host = request.get("onHost").and_then(Value::as_bool).unwrap_or(false);
            let platform = request.get("platform").and_then(Value::as_str).unwrap_or("");
            let platforms = request
                .get("pageByOpenBotOn")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            bool_result(on_host || platforms.iter().any(|item| item.as_str() == Some(platform)))
        }
        "firstHttpsPage" => {
            let lines = request.get("lines").and_then(Value::as_array).ok_or_else(invalid)?;
            let found = lines.iter().find_map(|line| {
                let href = line.as_object()?;
                if href.get("protocol").and_then(Value::as_str) == Some("https:")
                    && href.get("hasUserinfo").and_then(Value::as_bool) != Some(true)
                {
                    href.get("href").and_then(Value::as_str).map(str::to_string)
                } else {
                    None
                }
            });
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "posixScript" => {
            let page = request.get("page").and_then(Value::as_str).ok_or_else(invalid)?;
            let escaped = page.replace('\'', "'\\''");
            string_result(&format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{escaped}'\n"))
        }
        "windowsScript" => string_result("@echo off\r\nsetlocal EnableDelayedExpansion\r\nset \"address=%~1\"\r\n>>\"%~dp0page\" echo(!address!\r\n"),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_capture_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_capture_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
