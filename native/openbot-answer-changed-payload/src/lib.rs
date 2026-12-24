use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn payload_all(input: &Map<String, Value>) -> Value {
    let field = |key: &str| input.get(key).cloned().unwrap_or(Value::Null);
    let mut payload = Map::new();
    payload.insert("step".to_string(), field("step"));
    payload.insert("basisKind".to_string(), field("basisKind"));
    payload.insert("settingsNull".to_string(), field("settingsNull"));
    payload.insert("nowPresent".to_string(), field("nowPresent"));
    payload.insert("nowKind".to_string(), field("nowKind"));
    payload.insert("kindSame".to_string(), field("kindSame"));
    payload.insert("nowFields".to_string(), field("nowFields"));
    payload.insert("resolvedSettings".to_string(), field("resolvedSettings"));
    payload.insert("inputsBasis".to_string(), Value::String(String::new()));
    payload.insert("inputsCurrent".to_string(), Value::String(String::new()));
    payload.insert("readsBefore".to_string(), Value::String(String::new()));
    payload.insert("readsNow".to_string(), Value::String(String::new()));
    payload.insert("beforePresent".to_string(), Value::Bool(false));
    payload.insert("edgesTo".to_string(), field("edgesTo"));
    payload.insert("sources".to_string(), field("sources"));
    let kind = input.get("basisKind").and_then(Value::as_str).unwrap_or("");
    if kind == "run" {
        payload.insert("beforePresent".to_string(), field("beforePresent"));
        payload.insert("readsBefore".to_string(), field("readsBefore"));
        payload.insert("readsNow".to_string(), field("readsNow"));
    } else if kind == "retry" {
        payload.insert("inputsBasis".to_string(), field("inputsBasis"));
        payload.insert("inputsCurrent".to_string(), field("inputsCurrent"));
    }
    Value::Object(payload)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "answerChangedPayloadAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(payload_all(input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_answer_changed_payload_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_answer_changed_payload_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
