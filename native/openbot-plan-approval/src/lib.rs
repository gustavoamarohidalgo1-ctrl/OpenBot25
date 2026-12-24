use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn js_cut(text: &str, limit: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find_map(|(index, ch)| {
        units += ch.len_utf16();
        (units > limit).then_some(index)
    });
    &text[..end.unwrap_or(text.len())]
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn plan_approval_question(request: &Value) -> Result<Value, String> {
    let text: Option<String> = match request.get("text") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Option::Some(text.clone()),
        Some(_) => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let limit = usize::try_from(limit).map_err(|_| invalid())?;
    let plan = text.unwrap_or_default();
    let trimmed = js_trim(&plan);
    let mut result = Map::new();
    if trimmed.is_empty() {
        result.insert("kind".to_string(), Value::String("empty".to_string()));
        result.insert("text".to_string(), Value::String(String::new()));
        return Ok(Value::Object(result));
    }
    if js_length(trimmed) > limit {
        let take = if limit == 0 {
            js_length(trimmed) - 1
        } else {
            limit - 1
        };
        result.insert("kind".to_string(), Value::String("truncated".to_string()));
        result.insert(
            "text".to_string(),
            Value::String(format!("{}\u{2026}", js_cut(trimmed, take))),
        );
        return Ok(Value::Object(result));
    }
    result.insert("kind".to_string(), Value::String("plain".to_string()));
    result.insert("text".to_string(), Value::String(trimmed.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "planApprovalQuestion" => plan_approval_question(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_plan_approval_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_plan_approval_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
