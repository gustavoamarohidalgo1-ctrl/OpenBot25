use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn late_answer_text(questions: &[Value], answers: &Map<String, Value>) -> Result<String, String> {
    let mut blocks: Vec<String> = Vec::new();
    for question in questions {
        let Some(record) = question.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let quoted = record
            .get("quoted")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let Some(values) = answers.get(id).and_then(Value::as_array) else {
            continue;
        };
        if values.is_empty() {
            continue;
        }
        let joined = values
            .iter()
            .filter_map(|item| item.as_str().map(|text| text.to_string()))
            .collect::<Vec<String>>()
            .join(", ");
        blocks.push(format!("{quoted}\n\n{joined}"));
    }
    Ok(blocks.join("\n\n"))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "lateAnswerTextFormat" => {
            let questions = request
                .get("questions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let answers = request
                .get("answers")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(late_answer_text(questions, answers)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_late_answer_text_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_late_answer_text_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
