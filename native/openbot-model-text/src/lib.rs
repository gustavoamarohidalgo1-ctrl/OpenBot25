use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_usize(value: &Value, key: &str) -> Option<usize> {
    value.get(key).and_then(Value::as_u64).map(|number| number as usize)
}

fn cut_end(text: &str, limit: usize) -> Result<(i64, String), String> {
    if !text.is_ascii() {
        return Err("invalidRequest".to_string());
    }
    if text.len() <= limit {
        return Ok((-1, String::new()));
    }
    Ok((limit as i64, text[..limit].to_string()))
}

fn json_stringified_len(text: &str) -> usize {
    let mut length = 2usize;
    for byte in text.bytes() {
        length += match byte {
            b'"' | b'\\' | 0x08 | 0x09 | 0x0a | 0x0c | 0x0d => 2,
            0x00..=0x1f => 6,
            _ => 1,
        };
    }
    length
}

fn json_string_fit(text: &str, limit: usize) -> Result<usize, String> {
    if !text.is_ascii() {
        return Err("invalidRequest".to_string());
    }
    let mut fits = 1usize;
    let mut too_long = std::cmp::min(text.len(), limit) + 1;
    while too_long - fits > 1 {
        let middle = (fits + too_long) / 2;
        if json_stringified_len(&text[..middle]) <= limit {
            fits = middle;
        } else {
            too_long = middle;
        }
    }
    Ok(fits)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "cutEnd" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = field_usize(&request, "limit").ok_or_else(|| "invalidRequest".to_string())?;
            let (end, cut) = cut_end(text, limit)?;
            let mut result = Map::new();
            result.insert("end".to_string(), Value::Number(end.into()));
            result.insert("cut".to_string(), Value::String(cut));
            Ok(Value::Object(result))
        }
        "jsonStringFit" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = field_usize(&request, "limit").ok_or_else(|| "invalidRequest".to_string())?;
            let fits = json_string_fit(text, limit)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Number(fits.into()));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_model_text_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_model_text_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
