use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn base_of(code: &str) -> &str {
    match code.find('-') {
        Some(index) => &code[..index],
        None => code,
    }
}

fn expand_codes(codes: &[String]) -> String {
    let mut expanded: Vec<String> = Vec::new();
    for (index, code) in codes.iter().enumerate() {
        if !expanded.iter().any(|entry| entry == code) {
            expanded.push(code.clone());
        }
        let next = codes.get(index + 1);
        let base = base_of(code);
        let push_base = code.contains('-')
            && match next {
                None => true,
                Some(following) => base_of(following) != base,
            }
            && !expanded.iter().any(|entry| entry == base);
        if push_base {
            expanded.push(base.to_string());
        }
    }
    expanded.join(",")
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "expandLanguageCodes" => {
            let codes_value = request
                .get("codes")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut codes: Vec<String> = Vec::new();
            for item in codes_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                codes.push(text.to_string());
            }
            string_result(expand_codes(&codes))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_language_codes_expand_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_language_codes_expand_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
