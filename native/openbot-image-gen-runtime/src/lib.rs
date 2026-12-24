use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn igr_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn igr_op_interrupt_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let turn_id = record
        .get("turnId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut interrupt_ops: Vec<Value> = Vec::new();
    if let Some(operations) = record.get("operations").and_then(Value::as_array) {
        for operation in operations {
            interrupt_ops.push(Value::Bool(flag_of(operation, "keyMatches")));
        }
    }
    let mut interrupt_messages: Vec<Value> = Vec::new();
    if let Some(messages) = record.get("messages").and_then(Value::as_array) {
        for message in messages {
            let turn_match = message.get("turnId").and_then(Value::as_str) == Some(turn_id);
            let status = message.get("status").and_then(Value::as_str).unwrap_or("");
            let interrupt = turn_match
                && flag_of(message, "hasMedia")
                && status != "completed"
                && status != "failed"
                && status != "interrupted";
            interrupt_messages.push(Value::Bool(interrupt));
        }
    }
    let mut out = Map::new();
    out.insert("interruptOps".to_string(), Value::Array(interrupt_ops));
    out.insert(
        "interruptMessages".to_string(),
        Value::Array(interrupt_messages),
    );
    igr_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "interruptPlan" => igr_op_interrupt_plan(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_image_gen_runtime_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_image_gen_runtime_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
