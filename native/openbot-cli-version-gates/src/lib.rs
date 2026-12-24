use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn js_number(segment: &str) -> Option<f64> {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return Some(0.0);
    }
    trimmed.parse::<f64>().ok()
}

fn is_minimum(version: &str, minimum: &[i64]) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    for (index, required) in minimum.iter().enumerate() {
        let part = parts.get(index).and_then(|segment| js_number(segment));
        match part {
            Some(value) if value > *required as f64 => return true,
            Some(value) if value < *required as f64 => return false,
            _ => {}
        }
    }
    true
}


fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "claudePromptSnapshot" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_minimum(version, &[2, 1, 263]))
        }
        "codexDynamicSubagent" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_minimum(version, &[0, 162, 0]))
        }
        "codexMcpToolList" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_minimum(version, &[0, 164, 0]))
        }
        "antigravityStateFolders" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_minimum(version, &[1, 5, 3]))
        }
        "antigravityReportsUsage" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_minimum(version, &[1, 5, 16]))
        }
        "antigravityUsageCommand" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_minimum(version, &[1, 5, 22]))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_cli_version_gates_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_cli_version_gates_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
