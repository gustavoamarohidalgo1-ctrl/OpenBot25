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

fn pair_list(value: &Value) -> Result<Vec<(&str, &str)>, String> {
    let Some(items) = value.as_array() else {
        return Err("invalidRequest".to_string());
    };
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for item in items {
        let Some(pair) = item.as_array() else {
            return Err("invalidRequest".to_string());
        };
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let Some(key) = pair[0].as_str() else {
            return Err("invalidRequest".to_string());
        };
        let Some(text) = pair[1].as_str() else {
            return Err("invalidRequest".to_string());
        };
        pairs.push((key, text));
    }
    Ok(pairs)
}

fn header_entries(entries: &[Value], name: &str, value: &str) -> Result<Value, String> {
    let owned = Value::Array(entries.to_vec());
    let pairs = pair_list(&owned)?;
    let lower_name = name.to_lowercase();
    let mut out: Vec<Value> = Vec::new();
    let mut replaced = false;
    for (key, text) in pairs {
        if key.to_lowercase() == lower_name && key != name {
            continue;
        }
        if key == name {
            out.push(Value::Array(vec![
                Value::String(key.to_string()),
                Value::String(value.to_string()),
            ]));
            replaced = true;
        } else {
            out.push(Value::Array(vec![
                Value::String(key.to_string()),
                Value::String(text.to_string()),
            ]));
        }
    }
    if !replaced {
        out.push(Value::Array(vec![
            Value::String(name.to_string()),
            Value::String(value.to_string()),
        ]));
    }
    Ok(Value::Array(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "isAllowedMainUrl" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let persistable = request.get("persistable").and_then(Value::as_bool).unwrap_or(false);
            bool_result(value == "about:blank" || persistable)
        }
        "setRequestHeaderEntries" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), header_entries(entries, name, value)?);
            Ok(Value::Object(result))
        }
        "logUrlHost" => {
            let hostname = request.get("hostname").and_then(Value::as_str);
            let stored = match hostname {
                Some(text) => Value::String(text.to_string()),
                None => Value::Null,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_policy_url_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_policy_url_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
