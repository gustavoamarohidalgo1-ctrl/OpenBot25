use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn is_uuid_v4(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() != 36 {
        return false;
    }
    for (index, text) in chars.iter().enumerate() {
        let valid = match index {
            8 | 13 | 18 | 23 => *text == '-',
            14 => *text == '4',
            19 => matches!(text, '8' | '9' | 'a' | 'b' | 'A' | 'B'),
            _ => text.is_ascii_hexdigit(),
        };
        if !valid {
            return false;
        }
    }
    true
}

fn is_generated_agent_id(value: &str) -> bool {
    for prefix in ["agent-", "bot-"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return is_uuid_v4(rest);
        }
    }
    false
}

fn parse_pending_entry(name: &str, is_file: bool) -> Value {
    if !is_file {
        return Value::Null;
    }
    let parts: Vec<&str> = name.split('.').collect();
    if parts.len() != 3 || parts[2] != "pending" {
        return Value::Null;
    }
    if !is_generated_agent_id(parts[0]) || !is_uuid_v4(parts[1]) {
        return Value::Null;
    }
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(parts[0].to_string()));
    out.insert("operationId".to_string(), Value::String(parts[1].to_string()));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "parsePendingEntry" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let is_file = request.get("isFile").and_then(Value::as_bool).unwrap_or(false);
            value_result(parse_pending_entry(name, is_file))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_profile_creation_recovery_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_profile_creation_recovery_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
