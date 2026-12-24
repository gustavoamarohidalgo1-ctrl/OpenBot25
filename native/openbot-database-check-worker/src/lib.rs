use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(integer) => integer.to_string(),
            None => number.as_f64().map(|text| text.to_string()).unwrap_or_default(),
        },
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn decision(problems: Value, failure: String, code: i64, outcome: &str) -> Value {
    let mut out = Map::new();
    out.insert("outcome".to_string(), Value::String(outcome.to_string()));
    out.insert("problems".to_string(), problems);
    out.insert("failure".to_string(), Value::String(failure));
    out.insert("code".to_string(), Value::from(code));
    Value::Object(out)
}

fn check_decision(message: &Value, database_path: &str, base_name: &str) -> Value {
    let Value::Object(map) = message else {
        return decision(Value::Array(Vec::new()), String::new(), 0, "invalid");
    };
    if let Some(Value::Array(problems)) = map.get("problems") {
        return decision(Value::Array(problems.clone()), String::new(), 0, "problems");
    }
    let failure = js_string(map.get("failure")).replace(database_path, base_name);
    let code = map
        .get("code")
        .and_then(Value::as_f64)
        .map(|text| text as i64)
        .unwrap_or(0);
    if matches!(code & 0xff, 11 | 26) {
        decision(Value::Array(Vec::new()), failure, code, "damaged")
    } else {
        decision(Value::Array(Vec::new()), failure, code, "other")
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "checkResultDecision" => {
            let message = request.get("message").ok_or_else(|| "invalidRequest".to_string())?;
            let database_path = request
                .get("databasePath")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let base_name = request
                .get("baseName")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), check_decision(message, database_path, base_name));
            Ok(Value::Object(result))
        }
        "redactDatabasePath" => {
            let failure = request
                .get("failure")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let database_path = request
                .get("databasePath")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let base_name = request
                .get("baseName")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(failure.replace(database_path, base_name)),
            );
            Ok(Value::Object(result))
        }
        "codeOrZero" => {
            let message = request.get("message").ok_or_else(|| "invalidRequest".to_string())?;
            let code = message
                .as_object()
                .and_then(|map| map.get("code"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(code));
            Ok(Value::Object(result))
        }
        "isDamagedCode" => {
            let code = request
                .get("code")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let masked = code as i64 & 0xff;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(matches!(masked, 11 | 26)));
            Ok(Value::Object(result))
        }
        "isProblemsMessage" => {
            let message = request.get("message").ok_or_else(|| "invalidRequest".to_string())?;
            let found = message
                .as_object()
                .and_then(|map| map.get("problems"))
                .map(|value| value.is_array())
                .unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(found));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_database_check_worker_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_database_check_worker_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
