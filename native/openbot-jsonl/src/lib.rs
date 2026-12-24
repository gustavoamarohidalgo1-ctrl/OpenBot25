use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const NEWLINE: u8 = 0x0a;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_u64(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

fn hex_value(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("invalidRequest".to_string()),
    }
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("invalidRequest".to_string());
    }
    let mut out = Vec::with_capacity(pairs.len());
    for pair in pairs {
        out.push(hex_value(pair[0])? * 16 + hex_value(pair[1])?);
    }
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "limitLine" => {
            let limit = field_u64(&request, "limit").ok_or_else(|| "invalidRequest".to_string())?;
            let line_bytes = field_u64(&request, "lineBytes").ok_or_else(|| "invalidRequest".to_string())?;
            let chunk = decode_hex(field_str(&request, "chunkHex").unwrap_or(""))?;
            let first = chunk.iter().position(|byte| *byte == NEWLINE);
            let ended = first.map_or(0, |index| line_bytes + index as u64);
            let next = match first {
                None => line_bytes + chunk.len() as u64,
                Some(_) => {
                    let last = chunk.iter().rposition(|byte| *byte == NEWLINE).unwrap_or(0);
                    chunk.len() as u64 - last as u64 - 1
                }
            };
            let mut result = Map::new();
            result.insert("overflow".to_string(), Value::Bool(ended.max(next) > limit));
            result.insert("nextLineBytes".to_string(), Value::Number(next.into()));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_jsonl_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_jsonl_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
