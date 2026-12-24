use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn apply_readable(given_entries: &[Value], inputs: &[String]) -> Result<Value, String> {
    let mut given: Vec<(String, String)> = Vec::new();
    for entry in given_entries {
        let Some(record) = entry.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let key = record
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let lines = record
            .get("lines")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        match given.iter_mut().find(|(existing, _)| existing == &key) {
            Some(slot) => {
                slot.1 = lines;
            }
            None => given.push((key, lines)),
        }
    }
    let mut out: Vec<Value> = Vec::new();
    if given.is_empty() {
        for input in inputs {
            out.push(Value::String(input.clone()));
        }
        return Ok(Value::Array(out));
    }
    for input in inputs {
        let trimmed = input.trim();
        let replaced = given
            .iter()
            .find(|(key, _)| key == trimmed)
            .map(|(_, lines)| lines.clone());
        out.push(Value::String(replaced.unwrap_or_else(|| input.clone())));
    }
    Ok(Value::Array(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "readableInputsApply" => {
            let given_entries = request
                .get("givenEntries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let inputs_value = request
                .get("inputs")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut inputs: Vec<String> = Vec::new();
            for item in inputs_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                inputs.push(text.to_string());
            }
            value_result(apply_readable(given_entries, &inputs)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_readable_inputs_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_readable_inputs_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
