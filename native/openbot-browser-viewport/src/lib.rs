use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_safe_viewport(width: f64, height: f64, scale: f64) -> bool {
    width * height * scale * scale <= 8_388_608.0
}

fn budget_exceeded(pixels: f64, limit: f64) -> bool {
    if pixels.is_nan() || limit.is_nan() {
        return true;
    }
    if pixels.is_infinite() {
        return limit.is_finite();
    }
    if limit.is_infinite() {
        return false;
    }
    let excess = pixels - limit;
    excess > 0.0
}

fn scale_squared(scale: f64) -> f64 {
    let factor = scale;
    factor * factor
}

fn preset_value(width: i64, height: i64, scale: f64) -> Value {
    let mut out = Map::new();
    out.insert("width".to_string(), Value::from(width));
    out.insert("height".to_string(), Value::from(height));
    out.insert("scale".to_string(), Value::from(scale));
    Value::Object(out)
}

fn viewport_area(width: f64, height: f64) -> f64 {
    let columns = width;
    let rows = height;
    columns * rows
}

fn is_agent_session_key(value: &str) -> bool {
    value.len() == 32
        && value
            .chars()
            .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "isSafeViewport" => {
            let width = request
                .get("width")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let height = request
                .get("height")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let scale = request
                .get("scale")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_safe_viewport(width, height, scale))
        }
        "isAgentSessionKey" => {
            let value = request
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_agent_session_key(value))
        }
        "physicalPixels" => {
            let width = request
                .get("width")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let height = request
                .get("height")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let scale = request
                .get("scale")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let pixels = width * height * scale * scale;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(pixels));
            Ok(Value::Object(result))
        }
        "budgetExceeded" => {
            let pixels = request
                .get("pixels")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(budget_exceeded(pixels, limit))
        }
        "presetDimensionsAll" => {
            let preset = request.get("preset").and_then(Value::as_str);
            let stored = match preset {
                Some("desktop") => preset_value(1440, 900, 1.0),
                Some("tablet") => preset_value(820, 1180, 2.0),
                Some("mobile") => preset_value(390, 844, 3.0),
                _ => Value::Null,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        "viewportArea" => {
            let width = request
                .get("width")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let height = request
                .get("height")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(viewport_area(width, height)));
            Ok(Value::Object(result))
        }
        "scaleSquared" => {
            let scale = request
                .get("scale")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(scale_squared(scale)));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_viewport_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_viewport_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
