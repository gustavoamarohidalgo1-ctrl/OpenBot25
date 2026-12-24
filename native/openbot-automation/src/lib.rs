use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn join2(root: &str, name: &str, separator: &str) -> String {
    if root.is_empty() {
        name.to_string()
    } else if root.ends_with(separator) {
        format!("{root}{name}")
    } else {
        format!("{root}{separator}{name}")
    }
}

fn encode_uri_component(value: &str) -> String {
    let mut output = String::new();
    for byte in value.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if unreserved {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn power_shell_quote(value: &str) -> String {
    let mut quoted = String::from("'");
    for ch in value.chars() {
        if matches!(ch, '\'' | '\u{2018}'..='\u{201b}') {
            quoted.push(ch);
        }
        quoted.push(ch);
    }
    quoted.push('\'');
    quoted
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let separator = field_str(&request, "separator").unwrap_or("/");
    match op.as_str() {
        "automationRoot" => {
            let path = field_str(&request, "path").unwrap_or("");
            string_result(join2(path, "automation", separator))
        }
        "shellQuote" => string_result(shell_quote(field_str(&request, "value").unwrap_or(""))),
        "powerShellQuote" => {
            let value = field_str(&request, "value").unwrap_or("");
            string_result(power_shell_quote(value))
        }
        "automationRunPath" => {
            let agent_id = field_str(&request, "agentId").ok_or_else(|| "invalidRequest".to_string())?;
            let routine_id = field_str(&request, "routineId").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(format!(
                "/v1/agents/{}/routines/{}/run",
                encode_uri_component(agent_id),
                encode_uri_component(routine_id)
            ))
        }
        "automationRunCommand" => {
            let root = field_str(&request, "root").unwrap_or("");
            let agent_id = field_str(&request, "agentId").unwrap_or("");
            let routine_id = field_str(&request, "routineId").unwrap_or("");
            let payload = field_str(&request, "payload").unwrap_or("");
            let wait_id = field_str(&request, "waitId");
            let path = format!(
                "/v1/agents/{}/routines/{}/run",
                encode_uri_component(agent_id),
                encode_uri_component(routine_id)
            );
            let url = join2(root, "url", separator);
            let mut body_obj = Map::new();
            body_obj.insert("payload".to_string(), Value::String(payload.to_string()));
            if let Some(wait_id) = wait_id.filter(|text| !text.is_empty()) {
                body_obj.insert("waitId".to_string(), Value::String(wait_id.to_string()));
            }
            let body = serde_json::to_string(&Value::Object(body_obj)).map_err(|_| "invalidRequest".to_string())?;
            if field_str(&request, "platform") == Some("win32") {
                let token_file = join2(root, "token", separator);
                return string_result(
                    [
                        "Invoke-RestMethod -Method Post".to_string(),
                        format!(
                            "-Uri ((Get-Content -Raw {}).Trim() + {})",
                            power_shell_quote(&url),
                            power_shell_quote(&path)
                        ),
                        format!(
                            "-Headers @{{ Authorization = 'Bearer ' + (Get-Content -Raw {}).Trim() }}",
                            power_shell_quote(&token_file)
                        ),
                        format!("-ContentType 'application/json' -Body {}", power_shell_quote(&body)),
                    ]
                    .join(" "),
                );
            }
            let headers_file = join2(root, "headers", separator);
            string_result(
                [
                    format!("curl -sS -X POST \"$(cat {}){path}\"", shell_quote(&url)),
                    format!("-H @{}", shell_quote(&headers_file)),
                    format!("-H 'Content-Type: application/json' -d {}", shell_quote(&body)),
                ]
                .join(" "),
            )
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_automation_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_automation_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
