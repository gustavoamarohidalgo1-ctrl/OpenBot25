use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn strip_quotes(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let mut chars: Vec<char> = path.chars().collect();
    if chars.first().map(|value| *value == '\'' || *value == '"').unwrap_or(false) {
        chars.remove(0);
    }
    if chars.last().map(|value| *value == '\'' || *value == '"').unwrap_or(false) {
        chars.pop();
    }
    chars.iter().collect()
}

fn is_sep(value: char, windows: bool) -> bool {
    value == '/' || (windows && value == '\\')
}

fn base_name(path: &str, windows: bool) -> String {
    let chars: Vec<char> = path.chars().collect();
    let mut end = chars.len();
    while end > 0 && is_sep(chars[end - 1], windows) {
        end -= 1;
    }
    let mut start = 0;
    for (index, value) in chars.iter().enumerate().take(end) {
        if is_sep(*value, windows) {
            start = index + 1;
        }
    }
    chars[start..end].iter().collect()
}

fn file_name_candidate(path: &str, windows: bool) -> String {
    let stripped = strip_quotes(path);
    let base = base_name(&stripped, windows);
    if base.is_empty() {
        path.to_string()
    } else {
        base
    }
}

fn shown_path_candidate(path: &str, home: &str) -> String {
    let clean = strip_quotes(path);
    if clean == home {
        return "~".to_string();
    }
    let prefix = format!("{home}/");
    if clean.starts_with(&prefix) {
        return format!("~{}", &clean[home.len()..]);
    }
    clean
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "fileNameCandidate" => {
            let path = field_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = request.get("windows").and_then(Value::as_bool).unwrap_or(false);
            string_result(file_name_candidate(path, windows))
        }
        "shownPathCandidate" => {
            let path = field_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(shown_path_candidate(path, home))
        }
        "quoteExceeds" => {
            let length = request
                .get("length")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(length > limit));
            Ok(Value::Object(result))
        }
        "stripOuterQuotes" => {
            let path = field_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(strip_quotes(path))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_step_labels_path_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_step_labels_path_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
