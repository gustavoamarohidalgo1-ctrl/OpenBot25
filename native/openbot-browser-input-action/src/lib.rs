use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn input_action(tool: &str, args: &Map<String, Value>) -> Result<Value, String> {
    let present = |key: &str| args.get(key).is_some_and(|value| !value.is_null());
    let text_of = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = Map::new();
    let mut finish = |name: &str, target: Value, error: Option<String>| {
        out.insert("name".to_string(), Value::String(name.to_string()));
        out.insert("target".to_string(), target);
        match error {
            Some(message) => out.insert("error".to_string(), Value::String(message)),
            None => out.insert("error".to_string(), Value::Null),
        };
        Value::Object(out.clone())
    };
    match tool {
        "click" => Ok(finish("click", args.get("target").cloned().unwrap_or(Value::Null), None)),
        "type" => {
            if !present("target") && present("mode") {
                return Ok(finish("type", Value::Null, Some("type mode requires a target.".to_string())));
            }
            Ok(finish("type", args.get("target").cloned().unwrap_or(Value::Null), None))
        }
        "press" => Ok(finish("press", args.get("target").cloned().unwrap_or(Value::Null), None)),
        "hover" => Ok(finish("hover", args.get("target").cloned().unwrap_or(Value::Null), None)),
        "scroll" => {
            let delta_x = args.get("deltaX").and_then(Value::as_f64).unwrap_or(0.0);
            let delta_y = args.get("deltaY").and_then(Value::as_f64).unwrap_or(0.0);
            if delta_x == 0.0 && delta_y == 0.0 {
                return Ok(finish(
                    "scroll",
                    args.get("target").cloned().unwrap_or(Value::Null),
                    Some("scroll requires deltaX or deltaY.".to_string()),
                ));
            }
            Ok(finish("scroll", args.get("target").cloned().unwrap_or(Value::Null), None))
        }
        "select_option" => Ok(finish(
            "select-option",
            args.get("target").cloned().unwrap_or(Value::Null),
            None,
        )),
        "set_checked" => Ok(finish(
            "set-checked",
            args.get("target").cloned().unwrap_or(Value::Null),
            None,
        )),
        "drag" => Ok(finish("drag", args.get("source").cloned().unwrap_or(Value::Null), None)),
        "upload_files" => Ok(finish(
            "upload-files",
            args.get("target").cloned().unwrap_or(Value::Null),
            None,
        )),
        _ => {
            let _ = text_of("unused");
            Err("invalidRequest".to_string())
        }
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "browserInputActionAll" => {
            let tool = request
                .get("tool")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let args = request
                .get("args")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(input_action(tool, args)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_input_action_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_input_action_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
