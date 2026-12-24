use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn earlier_plan(turn_id: &str, plan_type: &str, messages: &[Value]) -> Result<Value, String> {
    for item in messages.iter().rev() {
        let Some(message) = item.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let Some(message_turn) = message.get("turnId").and_then(Value::as_str) else {
            return Err("invalidRequest".to_string());
        };
        if message_turn == turn_id {
            continue;
        }
        if message.get("stopped").and_then(Value::as_bool) == Some(true) {
            return Ok(Value::Null);
        }
        if message.get("itemType").and_then(Value::as_str) == Some(plan_type) {
            return Ok(match message.get("plan") {
                Some(value) if !value.is_null() => value.clone(),
                _ => Value::Null,
            });
        }
    }
    Ok(Value::Null)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "earlierPlan" => {
            let turn_id = field_str(&request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
            let plan_type = field_str(&request, "planType").ok_or_else(|| "invalidRequest".to_string())?;
            let messages = request
                .get("messages")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(earlier_plan(turn_id, plan_type, messages)?)
        }
        "hasEarlierChat" => {
            let has_reset = request.get("hasReset").and_then(Value::as_bool).unwrap_or(false);
            let count = request
                .get("count")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(has_earlier_chat(has_reset, count)));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn has_earlier_chat(has_reset: bool, count: i64) -> bool {
    has_reset && count > 0
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_earlier_plan_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_earlier_plan_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
