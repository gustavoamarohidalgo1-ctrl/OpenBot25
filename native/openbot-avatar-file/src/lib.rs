use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "isGif" => {
            let bytes = request.get("bytes").and_then(Value::as_array).ok_or_else(invalid)?;
            let prefix: Vec<u64> = bytes.iter().filter_map(Value::as_u64).collect();
            bool_result(prefix.len() >= 4 && prefix[..4] == [0x47, 0x49, 0x46, 0x38])
        }
        "webpDrawable" => {
            let length = request.get("length").and_then(Value::as_u64).ok_or_else(invalid)?;
            let word = request.get("word").and_then(Value::as_u64).ok_or_else(invalid)?;
            bool_result(length >= 8 + word)
        }
        "drawableDecision" => {
            let mime = request.get("mimeType").and_then(Value::as_str).unwrap_or("");
            if mime == "image/webp" {
                let webp_ok = request.get("webpOk").and_then(Value::as_bool).ok_or_else(invalid)?;
                return bool_result(webp_ok);
            }
            let has_decode = request.get("hasDecode").and_then(Value::as_bool).unwrap_or(false);
            if !has_decode {
                return bool_result(true);
            }
            let decode_ok = request.get("decodeOk").and_then(Value::as_bool).ok_or_else(invalid)?;
            bool_result(decode_ok)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_avatar_file_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_avatar_file_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "code": code, "ok": false }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "code": code, "ok": false }).to_string(),
        Err(_) => serde_json::json!({ "code": "internal", "ok": false }).to_string(),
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
