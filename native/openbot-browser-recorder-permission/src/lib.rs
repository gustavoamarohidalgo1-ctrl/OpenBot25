use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const RECORDER_ORIGIN: &str = "https://recorder.openbot.invalid";

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "isRecorderCapture" => {
            let permission = field_opt_str(&request, "permission").ok_or_else(|| "invalidRequest".to_string())?;
            let security_origin =
                field_opt_str(&request, "securityOrigin").ok_or_else(|| "invalidRequest".to_string())?;
            let media_types: Option<Vec<String>> = match request.get("mediaTypes") {
                Some(Value::Array(items)) => {
                    let mut out: Vec<String> = Vec::new();
                    for item in items {
                        out.push(item.as_str().ok_or_else(|| "invalidRequest".to_string())?.to_string());
                    }
                    Some(out)
                }
                _ => None,
            };
            let capture_starting = request
                .get("captureStarting")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let expected_origin = format!("{RECORDER_ORIGIN}/");
            let result = capture_starting
                && permission.as_deref() == Some("display-capture")
                && security_origin.as_deref() == Some(expected_origin.as_str())
                && media_types.as_ref().is_some_and(|types| types.len() == 1 && types[0] == "video");
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_recorder_permission_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_recorder_permission_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
