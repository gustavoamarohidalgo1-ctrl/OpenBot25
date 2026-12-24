use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn click_decision(value: &Value) -> Value {
    let mut out = Map::new();
    let Value::Object(map) = value else {
        out.insert("kind".to_string(), Value::String("none".to_string()));
        return Value::Object(out);
    };
    let frame_left = map.get("frameLeft").and_then(Value::as_f64);
    let frame_top = map.get("frameTop").and_then(Value::as_f64);
    if frame_left.is_none() || frame_top.is_none() {
        let Some(role) = map.get("role").and_then(Value::as_str) else {
            out.insert("kind".to_string(), Value::String("none".to_string()));
            return Value::Object(out);
        };
        let name = map.get("name").and_then(Value::as_str).unwrap_or("");
        out.insert("kind".to_string(), Value::String("target".to_string()));
        out.insert("role".to_string(), Value::String(role.to_string()));
        out.insert("name".to_string(), Value::String(name.to_string()));
        out.insert("frameLeft".to_string(), Value::Null);
        out.insert("frameTop".to_string(), Value::Null);
        return Value::Object(out);
    }
    out.insert("kind".to_string(), Value::String("frame".to_string()));
    out.insert("role".to_string(), Value::Null);
    out.insert("name".to_string(), Value::Null);
    out.insert("frameLeft".to_string(), Value::from(frame_left.unwrap()));
    out.insert("frameTop".to_string(), Value::from(frame_top.unwrap()));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "clickTargetDecision" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(click_decision(value))
        }
        "framePoint" => {
            let x = request
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let y = request
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let left = request
                .get("frameLeft")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let top = request
                .get("frameTop")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut point = Map::new();
            point.insert("x".to_string(), Value::from(x - left));
            point.insert("y".to_string(), Value::from(y - top));
            value_result(Value::Object(point))
        }
        "roundPoint" => {
            let x = request
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let y = request
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut point = Map::new();
            point.insert("x".to_string(), Value::from(js_round(x)));
            point.insert("y".to_string(), Value::from(js_round(y)));
            value_result(Value::Object(point))
        }
        "depthExceeded" => {
            let depth = request
                .get("depth")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(depth > 8));
            Ok(Value::Object(result))
        }
        "clickFrameGlobal" => {
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String("__openbotClickFrame".to_string()),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_user_click_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_user_click_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
