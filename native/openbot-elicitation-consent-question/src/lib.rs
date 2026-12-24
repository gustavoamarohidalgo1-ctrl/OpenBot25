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

struct ConsentInput<'a> {
    message: Option<&'a str>,
    subject: &'a str,
    persist_always: bool,
    header_limit: f64,
    question_limit: f64,
    decision_id: &'a str,
    allow_once: &'a str,
    allow_always: &'a str,
    decline: &'a str,
}

fn consent_question(input: &ConsentInput) -> Value {
    let message = input.message;
    let subject = input.subject;
    let persist_always = input.persist_always;
    let header_limit = input.header_limit;
    let question_limit = input.question_limit;
    let decision_id = input.decision_id;
    let allow_once = input.allow_once;
    let allow_always = input.allow_always;
    let decline = input.decline;
    let Some(raw_message) = message else {
        return Value::Null;
    };
    let trimmed = raw_message.trim();
    if trimmed.is_empty() {
        return Value::Null;
    }
    let mut options: Vec<Value> = Vec::new();
    let mut once = Map::new();
    once.insert("label".to_string(), Value::String(allow_once.to_string()));
    once.insert(
        "description".to_string(),
        Value::String(format!("Allow this {subject} request.")),
    );
    options.push(Value::Object(once));
    if persist_always {
        let mut always = Map::new();
        always.insert("label".to_string(), Value::String(allow_always.to_string()));
        always.insert(
            "description".to_string(),
            Value::String(format!("Remember this access for future {subject} requests.")),
        );
        options.push(Value::Object(always));
    }
    let mut decline_option = Map::new();
    decline_option.insert("label".to_string(), Value::String(decline.to_string()));
    decline_option.insert(
        "description".to_string(),
        Value::String("Keep access blocked.".to_string()),
    );
    options.push(Value::Object(decline_option));
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(decision_id.to_string()));
    out.insert("header".to_string(), Value::String(take_chars(subject, header_limit)));
    out.insert(
        "question".to_string(),
        Value::String(take_chars(trimmed, question_limit)),
    );
    out.insert("isSecret".to_string(), Value::Bool(false));
    out.insert("options".to_string(), Value::Array(options));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "elicitationConsentQuestionAll" => {
            let text_field = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("");
            let message = request.get("message").and_then(Value::as_str);
            let persist_always = request.get("persistAlways").and_then(Value::as_bool).unwrap_or(false);
            let header_limit = request
                .get("headerLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let question_limit = request
                .get("questionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let input = ConsentInput {
                message,
                subject: text_field("subject"),
                persist_always,
                header_limit,
                question_limit,
                decision_id: text_field("decisionId"),
                allow_once: text_field("allowOnce"),
                allow_always: text_field("allowAlways"),
                decline: text_field("decline"),
            };
            value_result(consent_question(&input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_elicitation_consent_question_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_elicitation_consent_question_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
