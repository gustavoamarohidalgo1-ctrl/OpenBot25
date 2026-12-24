use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn catalog_names(entries: &[Value]) -> Result<String, String> {
    let mut namespaces: Vec<String> = Vec::new();
    let mut grouped: Vec<Vec<String>> = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let namespace = record
            .get("namespace")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let tool = record
            .get("tool")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        match namespaces.iter().position(|name| name == namespace) {
            Some(position) => grouped[position].push(tool.to_string()),
            None => {
                namespaces.push(namespace.to_string());
                grouped.push(vec![tool.to_string()]);
            }
        }
    }
    let mut groups: Vec<String> = Vec::new();
    for (namespace, tools) in namespaces.iter().zip(grouped.iter()) {
        groups.push(format!("{namespace}.{{{}}}", tools.join(", ")));
    }
    Ok(groups.join("; "))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "catalogNamesJoin" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(catalog_names(entries)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_catalog_names_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_catalog_names_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
