use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn may_name_tool(names: &[Value], discovery: &[Value]) -> Result<bool, String> {
    if names.len() != discovery.len() {
        return Err("invalidRequest".to_string());
    }
    for (name, flag) in names.iter().zip(discovery.iter()) {
        if name.as_str().is_none() {
            return Err("invalidRequest".to_string());
        }
        let Some(is_discovery) = flag.as_bool() else {
            return Err("invalidRequest".to_string());
        };
        if !is_discovery {
            return Ok(true);
        }
    }
    Ok(false)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "mayNameMcpTool" => {
            let names = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let discovery = request
                .get("discovery")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let _ = field_str(&request, "op");
            bool_result(may_name_tool(names, discovery)?)
        }
        "isDiscoveryQualified" => {
            let qualified = field_str(&request, "qualified").ok_or_else(|| "invalidRequest".to_string())?;
            let matched = matches!(
                qualified.strip_prefix("openbot.tool_"),
                Some("search" | "describe" | "call")
            );
            bool_result(matched)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_catalog_discovery_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tool_catalog_discovery_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
