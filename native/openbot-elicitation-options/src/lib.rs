use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn text_of(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn elicitation_value_all(
    has_property: bool,
    property_type: Option<&str>,
    first_answer: Option<&str>,
    one_of_const: Option<&str>,
    enum_matched: Option<&str>,
    number_value: Option<f64>,
    answers: &[String],
) -> Value {
    let first = first_answer.unwrap_or("");
    if !has_property {
        return Value::String(first.to_string());
    }
    if property_type == Some("array") {
        return Value::Array(answers.iter().map(|text| Value::String(text.clone())).collect());
    }
    if property_type == Some("boolean") {
        let lowered = first.to_lowercase();
        return Value::Bool(lowered == "yes" || lowered == "true" || lowered == "1");
    }
    if let Some(constant) = one_of_const {
        return Value::String(constant.to_string());
    }
    if let Some(matched) = enum_matched {
        return Value::String(matched.to_string());
    }
    if property_type == Some("number") || property_type == Some("integer") {
        return match number_value {
            Some(number) if number.is_finite() => Value::from(number),
            _ => Value::String(first.to_string()),
        };
    }
    Value::String(first.to_string())
}

fn command_text(is_record: bool, command_string: Option<&str>, parts: Option<&Vec<Value>>) -> Option<String> {
    if !is_record {
        return None;
    }
    if let Some(text) = command_string {
        return Some(text.to_string());
    }
    let items = parts?;
    let mut words: Vec<String> = Vec::new();
    for item in items {
        let text = item.as_str()?;
        words.push(text.to_string());
    }
    Some(words.join(" "))
}

fn prompt_questions_all(questions: &[Value]) -> Result<Value, String> {
    let mut out: Vec<Value> = Vec::new();
    for question in questions {
        let Some(record) = question.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let field = |key: &str| record.get(key).and_then(Value::as_str);
        let mut entry = Map::new();
        let id = field("id").unwrap_or_else(|| field("generatedId").unwrap_or(""));
        entry.insert("id".to_string(), Value::String(id.to_string()));
        entry.insert(
            "header".to_string(),
            Value::String(field("header").unwrap_or("Question").to_string()),
        );
        entry.insert(
            "question".to_string(),
            Value::String(
                field("question")
                    .unwrap_or("The agent needs more information.")
                    .to_string(),
            ),
        );
        if let Some(detail) = field("detail")
            && !detail.is_empty()
        {
            entry.insert("detail".to_string(), Value::String(detail.to_string()));
        }
        entry.insert(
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
        entry.insert("options".to_string(), options);
        if record.get("multiSelect").and_then(Value::as_bool) == Some(true) {
            entry.insert("multiSelect".to_string(), Value::Bool(true));
        }
        out.push(Value::Object(entry));
    }
    Ok(Value::Array(out))
}

fn options_all(property: &Map<String, Value>, description_limit: f64, label_limit: f64) -> Value {
    let cap = description_limit.max(0.0) as usize;
    let label_cap = if label_limit.is_finite() && label_limit > 0.0 { label_limit as usize } else { usize::MAX };
    if let Some(one_of) = property.get("oneOf").and_then(Value::as_array) {
        let mut out: Vec<Value> = Vec::new();
        for option in one_of {
            let Some(record) = option.as_object() else {
                continue;
            };
            let constant = text_of(record, "const");
            if constant.is_empty() {
                let has_const = record.get("const").and_then(Value::as_str).is_some();
                if !has_const {
                    continue;
                }
            }
            let title = record.get("title").and_then(Value::as_str);
            let label_text = match title {
                Some(text) if !text.is_empty() => text.to_string(),
                _ => constant,
            };
            let description: String = text_of(record, "description")
                .chars()
                .take(cap)
                .collect();
            let mut entry = Map::new();
            entry.insert(
                "label".to_string(),
                Value::String(label_text.chars().take(label_cap).collect()),
            );
            entry.insert("labelText".to_string(), Value::String(label_text));
            entry.insert("description".to_string(), Value::String(description));
            out.push(Value::Object(entry));
        }
        return Value::Array(out);
    }
    if let Some(enum_values) = property.get("enum").and_then(Value::as_array) {
        let mut out: Vec<Value> = Vec::new();
        for value in enum_values {
            let Some(text) = value.as_str() else {
                continue;
            };
            let mut entry = Map::new();
            entry.insert(
                "label".to_string(),
                Value::String(text.chars().take(label_cap).collect::<String>()),
            );
            entry.insert("labelText".to_string(), Value::String(text.to_string()));
            entry.insert("description".to_string(), Value::String(String::new()));
            out.push(Value::Object(entry));
        }
        return Value::Array(out);
    }
    if property.get("type").and_then(Value::as_str) == Some("boolean") {
        let yes = |label: &str| {
            let mut entry = Map::new();
            entry.insert(
                "label".to_string(),
                Value::String(label.chars().take(label_cap).collect::<String>()),
            );
            entry.insert("labelText".to_string(), Value::String(label.to_string()));
            entry.insert("description".to_string(), Value::String(String::new()));
            Value::Object(entry)
        };
        return Value::Array(vec![yes("Yes"), yes("No")]);
    }
    Value::Null
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "elicitationOptionsAll" => {
            let property = request
                .get("property")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let description_limit = request
                .get("descriptionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let label_limit = request.get("labelLimit").and_then(Value::as_f64).unwrap_or(f64::INFINITY);
            value_result(options_all(property, description_limit, label_limit))
        }
        "promptQuestionsAll" => {
            let questions = request
                .get("questions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(prompt_questions_all(questions)?)
        }
        "elicitationValueAll" => {
            let has_property = request.get("hasProperty").and_then(Value::as_bool).unwrap_or(false);
            let property_type = request.get("propertyType").and_then(Value::as_str);
            let first_answer = request.get("firstAnswer").and_then(Value::as_str);
            let one_of_const = request.get("oneOfConst").and_then(Value::as_str);
            let enum_matched = request.get("enumMatched").and_then(Value::as_str);
            let number_value = request.get("numberValue").and_then(Value::as_f64);
            let answers_value = request
                .get("answers")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut answers: Vec<String> = Vec::new();
            for item in answers_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                answers.push(text.to_string());
            }
            value_result(elicitation_value_all(

                has_property,
                property_type,
                first_answer,
                one_of_const,
                enum_matched,
                number_value,
                &answers,
            ))
        }
        "promptQuestionDetailAll" => {
            let detail = request.get("detail").and_then(Value::as_str);
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            if let Some(text) = detail {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    let sliced: String = trimmed.chars().take(limit.max(0.0) as usize).collect();
                    out.insert("detail".to_string(), Value::String(sliced));
                }
            }
            value_result(Value::Object(out))
        }
        "isElicitationOptionAnswerAll" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let answer = request.get("answer").and_then(Value::as_str);
            let label = request
                .get("label")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            let matches = Some(text) == answer || Some(label) == answer;
            result.insert("value".to_string(), Value::Bool(matches));
            Ok(Value::Object(result))
        }
        "commandTextAll" => {
            let is_record = request.get("isRecord").and_then(Value::as_bool).unwrap_or(false);
            let command_string = request.get("commandString").and_then(Value::as_str);
            let parts_value = request.get("commandParts").and_then(Value::as_array);
            let stored = command_text(is_record, command_string, parts_value);
            let mut result = Map::new();
            let stored_value = match stored {
                Some(text) => Value::String(text),
                None => Value::Null,
            };
            result.insert("value".to_string(), stored_value);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_elicitation_options_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_elicitation_options_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
