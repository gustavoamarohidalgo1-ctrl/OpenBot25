use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_or_null_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    let stored = match value {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("value".to_string(), stored);
    Ok(Value::Object(result))
}

fn text_field(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    record
        .get(key)
        .and_then(Value::as_str)
        .map(|text| text.to_string())
        .ok_or_else(|| "invalidRequest".to_string())
}

fn questions_problem(questions: &[Value], limits: &Map<String, Value>) -> Result<Option<String>, String> {
    let limit = |key: &str| -> Result<usize, String> {
        limits
            .get(key)
            .and_then(Value::as_f64)
            .map(|number| number.max(0.0) as usize)
            .ok_or_else(|| "invalidRequest".to_string())
    };
    let max_questions = limit("promptQuestions")?;
    let identifier = limit("identifier")?;
    let header_max = limit("promptHeader")?;
    let question_max = limit("promptQuestion")?;
    let options_max = limit("promptOptions")?;
    let label_max = limit("promptOptionLabel")?;
    let description_max = limit("promptOptionDescription")?;
    if questions.is_empty() {
        return Ok(Some(
            "questions must be a non-empty array of question objects, not text.".to_string(),
        ));
    }
    if questions.len() > max_questions {
        return Ok(Some(format!(
            "questions has {} items; the limit is {max_questions}.",
            questions.len()
        )));
    }
    let mut ids: Vec<String> = Vec::new();
    for (index, question) in questions.iter().enumerate() {
        let Some(record) = question.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let at = format!("questions[{index}]");
        let id = text_field(record, "id")?;
        if id.is_empty() || id.chars().count() > identifier {
            return Ok(Some(format!(
                "{at}.id must have 1 to {identifier} characters. Leave id out to get one."
            )));
        }
        if ids.iter().any(|seen| seen == &id) {
            return Ok(Some(format!(
                "{at}.id is the id of an earlier question. Give each question a different id, or leave id out."
            )));
        }
        ids.push(id);
        let header = text_field(record, "header")?;
        if header.chars().count() > header_max {
            return Ok(Some(format!(
                "{at}.header has {} characters; the limit is {header_max}.",
                header.chars().count()
            )));
        }
        let text = text_field(record, "question")?;
        if text.is_empty() || text.chars().count() > question_max {
            return Ok(Some(format!(
                "{at}.question must have 1 to {question_max} characters."
            )));
        }
        let options = match record.get("options") {
            None | Some(Value::Null) => continue,
            Some(Value::Array(items)) => items,
            Some(_) => return Err("invalidRequest".to_string()),
        };
        if options.len() > options_max {
            return Ok(Some(format!(
                "{at}.options has {} options; the limit is {options_max}. Keep the most likely options: the user can also type an answer.",
                options.len()
            )));
        }
        for (position, option) in options.iter().enumerate() {
            let Some(option_record) = option.as_object() else {
                return Err("invalidRequest".to_string());
            };
            let label = text_field(option_record, "label")?;
            if label.is_empty() || label.chars().count() > label_max {
                return Ok(Some(format!(
                    "{at}.options[{position}].label must have 1 to {label_max} characters."
                )));
            }
            let description = text_field(option_record, "description")?;
            if description.chars().count() > description_max {
                return Ok(Some(format!(
                    "{at}.options[{position}].description has {} characters; the limit is {description_max}.",
                    description.chars().count()
                )));
            }
        }
    }
    Ok(None)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "promptQuestionsProblemAll" => {
            let questions = request
                .get("questions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limits = request
                .get("limits")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_or_null_result(questions_problem(questions, limits)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_prompt_questions_problem_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_prompt_questions_problem_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
