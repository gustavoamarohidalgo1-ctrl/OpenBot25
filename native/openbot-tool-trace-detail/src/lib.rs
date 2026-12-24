use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn trace_detail(command: Option<&str>, send_message: bool, recipients: &[String]) -> Value {
    let chosen: Vec<String> = if send_message {
        recipients.to_vec()
    } else {
        Vec::new()
    };
    let mut out = Map::new();
    out.insert(
        "command".to_string(),
        match command {
            Some(text) => Value::String(text.to_string()),
            None => Value::Null,
        },
    );
    let stored = if chosen.is_empty() {
        Value::Null
    } else {
        Value::Array(chosen.into_iter().map(Value::String).collect::<Vec<Value>>())
    };
    out.insert("recipientAgentIds".to_string(), stored);
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "traceDetailDecision" => {
            let command = request.get("command").and_then(Value::as_str);
            let send_message = request.get("sendMessage").and_then(Value::as_bool).unwrap_or(false);
            let recipients_value = request
                .get("recipients")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut recipients: Vec<String> = Vec::new();
            for item in recipients_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                recipients.push(text.to_string());
            }
            value_result(trace_detail(command, send_message, &recipients))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_trace_detail_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tool_trace_detail_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
