use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn take_chars(text: &str, limit: f64) -> String {
    text.chars().take(limit.max(0.0) as usize).collect()
}

fn field_questions(entries: &[Value], header_limit: f64, question_limit: f64) -> Result<Value, String> {
    let mut out: Vec<Value> = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let field = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
        let mut question = Map::new();
        question.insert("id".to_string(), Value::String(field("id").to_string()));
        question.insert(
            "header".to_string(),
            Value::String(take_chars(field("header"), header_limit)),
        );
        question.insert(
            "question".to_string(),
            Value::String(take_chars(field("question"), question_limit)),
        );
        let detail = field("detail");
        if !detail.is_empty() {
            question.insert(
                "detail".to_string(),
                Value::String(take_chars(detail, question_limit)),
            );
        }
        question.insert(
            "isSecret".to_string(),
            Value::Bool(record.get("isSecret").and_then(Value::as_bool).unwrap_or(false)),
        );
        let options = match record.get("options") {
            Some(Value::Array(items)) => {
                let mut built: Vec<Value> = Vec::new();
                for item in items {
                    let Some(option) = item.as_object() else {
                        return Err("invalidRequest".to_string());
                    };
                    let mut built_option = Map::new();
                    built_option.insert(
                        "label".to_string(),
                        Value::String(
                            option
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or("Option")
                                .to_string(),
                        ),
                    );
                    built_option.insert(
                        "description".to_string(),
                        Value::String(
                            option
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        ),
                    );
                    built.push(Value::Object(built_option));
                }
                Value::Array(built)
            }
            _ => Value::Null,
        };
        question.insert("options".to_string(), options);
        out.push(Value::Object(question));
    }
    Ok(Value::Array(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "elicitationFieldQuestionsAll" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let header_limit = request
                .get("headerLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let question_limit = request
                .get("questionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(field_questions(entries, header_limit, question_limit)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_elicitation_field_questions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_elicitation_field_questions_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
