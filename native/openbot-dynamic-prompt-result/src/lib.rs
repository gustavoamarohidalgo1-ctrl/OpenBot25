use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn dynamic_result(questions: &[Value], answers: &Map<String, Value>) -> Result<Value, String> {
    let mut responses: Vec<Value> = Vec::new();
    for question in questions {
        let Some(record) = question.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let text = record
            .get("question")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let values = answers.get(&id).and_then(Value::as_array);
        let mut entry_text = format!(
            "{{\"id\":{},\"question\":{}",
            json_string(&id),
            json_string(&text)
        );
        match values {
            Some(items) if !items.is_empty() => {
                let answer_items = items
                    .iter()
                    .filter_map(|item| item.as_str().map(json_string))
                    .collect::<Vec<String>>()
                    .join(",");
                entry_text.push_str(&format!(
                    ",\"status\":\"answered\",\"answer\":[{answer_items}]}}"
                ));
            }
            _ => {
                entry_text.push_str(",\"status\":\"skipped\"}");
            }
        }
        responses.push(Value::String(entry_text));
    }
    let joined = responses
        .iter()
        .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
        .collect::<Vec<String>>()
        .join(",");
    let text = format!("{{\"responses\":[{joined}]}}");
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(text));
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(true));
    out.insert("contentItems".to_string(), Value::Array(vec![Value::Object(item)]));
    Ok(Value::Object(out))
}

fn json_string(text: &str) -> String {
    serde_json::to_string(&Value::String(text.to_string())).unwrap_or_else(|_| "\"\"".to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "dynamicPromptResultAll" => {
            let questions = request
                .get("questions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let answers = request
                .get("answers")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(dynamic_result(questions, answers)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_dynamic_prompt_result_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_dynamic_prompt_result_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
