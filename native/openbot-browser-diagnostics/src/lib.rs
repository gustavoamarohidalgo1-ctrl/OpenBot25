use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn number_field(value: &Value, key: &str) -> Result<f64, String> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn number_result(value: f64) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(value));
    Ok(Value::Object(result))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn newest_start(length: f64, undelivered: f64, limit: f64) -> f64 {
    if undelivered > 0.0 {
        (length - undelivered.min(limit)).max(0.0)
    } else {
        length
    }
}

fn push_ring_remove(length_after_push: f64, limit: f64) -> f64 {
    (length_after_push - limit).max(0.0)
}

fn cut_units(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

fn bounded_text(text: &str, max: f64) -> Result<String, String> {
    if max < 0.0 {
        return Err("invalidRequest".to_string());
    }
    let limit = max as usize;
    let taken = cut_units(text, limit);
    if taken.len() == text.len() {
        return Ok(text.to_string());
    }
    Ok(format!("{taken}…"))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "newestStart" => number_result(newest_start(
            number_field(&request, "length")?,
            number_field(&request, "undelivered")?,
            number_field(&request, "limit")?,
        )),
        "pushRingRemove" => number_result(push_ring_remove(
            number_field(&request, "lengthAfterPush")?,
            number_field(&request, "limit")?,
        )),
        "boundedText" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(bounded_text(text, number_field(&request, "max")?)?)
        }
        "errorCount" => {
            let levels = request
                .get("levels")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut count = 0usize;
            for level in levels {
                let Some(text) = level.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                if text == "error" {
                    count += 1;
                }
            }
            number_result(count as f64)
        }
        "advanceCursor" => number_result(number_field(&request, "current")?.max(number_field(&request, "next")?)),
        "keepsDiagnostic" => {
            let kind = request
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let level = request
                .get("level")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            number_result(if kind == "network" && level == "info" { 0.0 } else { 1.0 })
        }
        "actionKeeps" => {
            let outcome = request
                .get("outcome")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let detail = request.get("detail").and_then(Value::as_str).unwrap_or("");
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(outcome != "success" || !detail.is_empty()),
            );
            Ok(Value::Object(result))
        }
        "tailStart" => {
            let length = number_field(&request, "length")?;
            let keep = number_field(&request, "keep")?;
            number_result((length - keep).max(0.0))
        }
        "levelIsError" => {
            let level = request
                .get("level")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            number_result(if level_is_error(level) { 1.0 } else { 0.0 })
        }
        "kindIsNetwork" => {
            let kind = request
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(kind_is_network(kind)));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn level_is_error(level: &str) -> bool {
    level == "error"
}

fn kind_is_network(kind: &str) -> bool {
    kind == "network"
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_diagnostics_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_diagnostics_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
