use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn detached_result(kind: &str, note: &str) -> Value {
    if kind == "user-input" {
        let mut out = Map::new();
        out.insert("answers".to_string(), Value::Object(Map::new()));
        out.insert("note".to_string(), Value::String(note.to_string()));
        return Value::Object(out);
    }
    let quoted_note =
        serde_json::to_string(&Value::String(note.to_string())).unwrap_or_else(|_| "\"\"".to_string());
    let text = format!("{{\"status\":\"waiting\",\"next\":{quoted_note}}}");
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(text));
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(true));
    out.insert("contentItems".to_string(), Value::Array(vec![Value::Object(item)]));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "detachedPromptResultAll" => {
            let kind = request
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let note = request
                .get("note")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(detached_result(kind, note))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_detached_prompt_result_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_detached_prompt_result_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
