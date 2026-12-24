use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

mod boundary;

fn rm_op_settle_limit(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let raw = record.get("raw").and_then(Value::as_str).unwrap_or("");
    let units: Vec<u16> = raw.encode_utf16().collect();
    let find_from = |needle: &[u16], from: usize| -> Option<usize> {
        if needle.is_empty() || from + needle.len() > units.len() {
            return None;
        }
        (from..=units.len() - needle.len()).find(|&at| &units[at..at + needle.len()] == needle)
    };
    let to_units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let pem_start = to_units(record.get("pemStart").and_then(Value::as_str).unwrap_or(""));
    let pem_end = to_units(record.get("pemEnd").and_then(Value::as_str).unwrap_or(""));
    let pem_dashes = to_units(record.get("pemDashes").and_then(Value::as_str).unwrap_or(""));
    let mut start = record.get("settled").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let distant = record.get("distant").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let longest = record.get("longestBlock").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let result_units = loop {
        let Some(found) = find_from(&pem_start, start) else {
            break distant;
        };
        start = found;
        if start >= distant {
            break distant;
        }
        let end_line = find_from(&pem_end, start);
        let close = end_line.and_then(|at| find_from(&pem_dashes, at + pem_end.len()));
        let Some(close_at) = close else {
            break if units.len().saturating_sub(start) > longest { distant } else { start };
        };
        let end = close_at + pem_dashes.len();
        if end > distant {
            break start;
        }
        start = end;
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(result_units as i64));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "settleLimit" => rm_op_settle_limit(&request),
        "settledBoundary" => {
            let raw = request.get("raw").and_then(Value::as_str).unwrap_or("");
            let settled = request
                .get("settled")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())? as usize;
            if settled > raw.encode_utf16().count() {
                return Err("invalidRequest".to_string());
            }
            let boundary = boundary::settled_boundary(raw, settled);
            let mut result = Map::new();
            result.insert("boundary".to_string(), Value::Number(boundary.into()));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_reply_mask_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_reply_mask_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
