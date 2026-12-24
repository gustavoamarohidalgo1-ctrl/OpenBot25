use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn present(args: &Map<String, Value>, key: &str) -> bool {
    args.get(key).is_some_and(|value| !value.is_null())
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "inputAction" => {
            let tool = field_str(&request, "tool").ok_or_else(|| "invalidRequest".to_string())?;
            let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
            let target = args.get("target").cloned().unwrap_or(Value::Null);
            let descriptor = |name: &str, options: Value| -> String {
                serde_json::json!({ "name": name, "target": target.clone(), "options": options }).to_string()
            };
            let error = |message: &str| -> String {
                serde_json::json!({ "error": message }).to_string()
            };
            let result = match tool {
                "click" => {
                    let mut options = serde_json::Map::new();
                    for key in ["button", "clickCount", "modifiers"] {
                        if let Some(value) = args.get(key) {
                            options.insert(key.to_string(), value.clone());
                        }
                    }
                    descriptor("click", Value::Object(options))
                }
                "type" => {
                    if !present(&args, "target") && present(&args, "mode") {
                        error("type mode requires a target.")
                    } else {
                        let mut options = serde_json::Map::new();
                        if present(&args, "target") {
                            let mode = args
                                .get("mode")
                                .and_then(Value::as_str)
                                .unwrap_or("replace")
                                .to_string();
                            options.insert("mode".to_string(), Value::String(mode));
                        }
                        options.insert(
                            "submit".to_string(),
                            Value::Bool(args.get("submit").and_then(Value::as_bool) == Some(true)),
                        );
                        serde_json::json!({
                            "name": "type",
                            "target": target.clone(),
                            "text": args.get("text").cloned().unwrap_or(Value::Null),
                            "options": Value::Object(options),
                        })
                        .to_string()
                    }
                }
                "press" => descriptor(
                    "press",
                    serde_json::json!({ "key": args.get("key").cloned().unwrap_or(Value::Null) }),
                ),
                "hover" => descriptor("hover", Value::Object(serde_json::Map::new())),
                "scroll" => {
                    let delta_x = args.get("deltaX").and_then(Value::as_f64).unwrap_or(0.0);
                    let delta_y = args.get("deltaY").and_then(Value::as_f64).unwrap_or(0.0);
                    if delta_x == 0.0 && delta_y == 0.0 {
                        error("scroll requires deltaX or deltaY.")
                    } else {
                        descriptor(
                            "scroll",
                            serde_json::json!({
                                "deltaX": args.get("deltaX").cloned().unwrap_or(Value::from(0)),
                                "deltaY": args.get("deltaY").cloned().unwrap_or(Value::from(0)),
                            }),
                        )
                    }
                }
                "select_option" => descriptor(
                    "select-option",
                    serde_json::json!({ "values": args.get("values").cloned().unwrap_or(Value::Null) }),
                ),
                "set_checked" => descriptor(
                    "set-checked",
                    serde_json::json!({ "checked": args.get("checked").cloned().unwrap_or(Value::Null) }),
                ),
                "drag" => serde_json::json!({
                    "name": "drag",
                    "target": args.get("source").cloned().unwrap_or(Value::Null),
                    "options": { "target": target.clone() },
                })
                .to_string(),
                "upload_files" => descriptor(
                    "upload-files",
                    serde_json::json!({ "paths": args.get("paths").cloned().unwrap_or(Value::Null) }),
                ),
                _ => serde_json::json!({ "kind": "unknown" }).to_string(),
            };
            string_result(result)
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_actions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_actions_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
