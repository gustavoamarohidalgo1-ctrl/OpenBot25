use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn resolution_all(questions: &[Value], answers: &Map<String, Value>) -> Result<Value, String> {
    if answers.is_empty() {
        let mut out = Map::new();
        out.insert("status".to_string(), Value::String("cancelled".to_string()));
        return Ok(Value::Object(out));
    }
    let mut responses = Map::new();
    for question in questions {
        let Some(record) = question.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let is_secret = record.get("isSecret").and_then(Value::as_bool).unwrap_or(false);
        let values = answers.get(&id).and_then(Value::as_array);
        let mut entry = Map::new();
        match values {
            Some(items) if !items.is_empty() => {
                entry.insert("status".to_string(), Value::String("answered".to_string()));
                if !is_secret {
                    entry.insert(
                        "answers".to_string(),
                        Value::Array(items.iter().filter_map(|item| item.as_str().map(|text| Value::String(text.to_string()))).collect()),
                    );
                }
            }
            _ => {
                entry.insert("status".to_string(), Value::String("skipped".to_string()));
            }
        }
        responses.insert(id, Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("answered".to_string()));
    out.insert("responses".to_string(), Value::Object(responses));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "promptResolutionAll" => {
            let questions = request
                .get("questions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let answers = request
                .get("answers")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(resolution_all(questions, answers)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_prompt_resolution_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_prompt_resolution_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
