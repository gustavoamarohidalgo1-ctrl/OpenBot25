use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn tool_call_name<'a>(
    bridged: Option<&'a str>,
    usage_server: Option<&'a str>,
    usage_tool: Option<&'a str>,
    tool: Option<&'a str>,
    name: Option<&'a str>,
) -> Option<String> {
    if let Some(text) = bridged {
        return Some(text.to_string());
    }
    if let (Some(server), Some(tool_name)) = (usage_server, usage_tool) {
        return Some(format!("{server}.{tool_name}"));
    }
    tool.or(name).map(|text| text.to_string())
}

fn is_shell_usage(usage_kind: Option<&str>, tool: Option<&str>) -> bool {
    usage_kind == Some("command") || tool == Some("bash") || tool == Some("powershell")
}

fn failure_mode(status: Option<&str>, is_shell: bool) -> String {
    if status != Some("failed") {
        return "none".to_string();
    }
    if is_shell {
        "shell".to_string()
    } else {
        "reported".to_string()
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "toolFailureMode" => {
            let status = field_str(&request, "status");
            let is_shell = request.get("isShell").and_then(Value::as_bool).unwrap_or(false);
            string_result(failure_mode(status, is_shell))
        }
        "toolCallNameAll" => {
            let bridged = request.get("bridged").and_then(Value::as_str);
            let usage_server = request.get("usageServer").and_then(Value::as_str);
            let usage_tool = request.get("usageTool").and_then(Value::as_str);
            let tool = request.get("tool").and_then(Value::as_str);
            let name = request.get("name").and_then(Value::as_str);
            let resolved = tool_call_name(bridged, usage_server, usage_tool, tool, name);
            let mut result = Map::new();
            let stored = match resolved {
                Some(text) => Value::String(text.to_string()),
                None => Value::Null,
            };
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        "isShellUsage" => {
            let usage_kind = request.get("usageKind").and_then(Value::as_str);
            let tool = request.get("tool").and_then(Value::as_str);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(is_shell_usage(usage_kind, tool)),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_failure_mode_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tool_failure_mode_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
