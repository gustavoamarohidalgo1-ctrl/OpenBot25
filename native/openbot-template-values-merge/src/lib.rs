use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn merge_values(initial_names: &[String], entries: &[Value]) -> Result<Value, String> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for name in initial_names {
        pairs.push((name.clone(), String::new()));
    }
    for entry in entries {
        let Some(record) = entry.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let present = record.get("present").and_then(Value::as_bool).unwrap_or(false);
        if !present {
            continue;
        }
        let name = record
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let text = record
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        match pairs.iter_mut().find(|(existing, _)| existing == &name) {
            Some(slot) => {
                slot.1 = text;
            }
            None => pairs.push((name, text)),
        }
    }
    Ok(Value::Array(
        pairs
            .into_iter()
            .map(|(name, text)| Value::Array(vec![Value::String(name), Value::String(text)]))
            .collect::<Vec<Value>>(),
    ))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "mergeTemplateValues" => {
            let initial_value = request
                .get("initialNames")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut initial_names: Vec<String> = Vec::new();
            for item in initial_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                initial_names.push(text.to_string());
            }
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(merge_values(&initial_names, entries)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_template_values_merge_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_template_values_merge_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
