use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_str_array(value: &Value, key: &str) -> Option<Vec<String>> {
    let items = value.get(key)?.as_array()?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        result.push(item.as_str()?.to_string());
    }
    Some(result)
}


fn hashed_name(name: &str) -> String {
    let input = format!("external:{name}");
    let digest = Sha256::digest(input.as_bytes());
    let mut result = String::from("openbot_");
    for byte in &digest[..4] {
        result.push_str(&format!("{byte:02x}"));
    }
    result
}


fn array_result(value: Vec<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(value.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn pk_op_skill_read_note(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let guide = record.get("guideUri").and_then(Value::as_str).unwrap_or("");
    let server_name = record.get("serverName").and_then(Value::as_str).unwrap_or("");
    let text = format!(
        " is an MCP resource, not a file, so read cannot open it. Load read_mcp_resource with tool_search, then call it with this uri and the server that lists it. The Computer Use guide {guide} is on server {server_name}."
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "piSkillReadNote" => pk_op_skill_read_note(&request),
        "serverKeys" => {
            let names = field_str_array(&request, "names").ok_or_else(|| "invalidRequest".to_string())?;
            array_result(names.iter().map(|name| hashed_name(name)).collect())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_pi_server_keys_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_pi_server_keys_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
