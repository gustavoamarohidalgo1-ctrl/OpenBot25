use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_f64(request: &Value, field: &str) -> Result<f64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()).ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn frame_pacer_offer(request: &Value) -> Result<Value, String> {
    let now_ms = required_f64(request, "nowMs")?;
    let has_last = required_bool(request, "hasLast")?;
    let last_emitted_at = required_f64(request, "lastEmittedAt")?;
    let has_timer = required_bool(request, "hasTimer")?;
    let minimum_interval_ms = required_f64(request, "minimumIntervalMs")?;
    if !has_last {
        let mut result = Map::new();
        result.insert("kind".to_string(), Value::String("emit".to_string()));
        return Ok(Value::Object(result));
    }
    let wait = minimum_interval_ms - (now_ms - last_emitted_at);
    let mut result = Map::new();
    if wait <= 0.0 && !has_timer {
        result.insert("kind".to_string(), Value::String("emit".to_string()));
        return Ok(Value::Object(result));
    }
    result.insert("kind".to_string(), Value::String("hold".to_string()));
    result.insert(
        "delayMs".to_string(),
        serde_json::Number::from_f64(wait)
            .map(Value::Number)
            .unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "framePacerOffer" => frame_pacer_offer(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_frame_pacing_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_frame_pacing_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
