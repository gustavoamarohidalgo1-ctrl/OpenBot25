use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn js_trim(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &text[start..end]
}

fn normalize_site(hostname: &str, max_length: usize) -> Option<String> {
    let lowered = hostname.to_ascii_lowercase();
    let without_dot = lowered.strip_suffix('.').unwrap_or(&lowered);
    let site = without_dot.strip_prefix("www.").unwrap_or(without_dot);
    if site.is_empty() || site.chars().count() > max_length {
        None
    } else {
        Some(site.to_string())
    }
}

fn sites_for_host(site: Option<&str>) -> Vec<String> {
    let Some(site) = site else {
        return Vec::new();
    };
    if site.is_empty() {
        return Vec::new();
    }
    let labels: Vec<&str> = site.split('.').collect();
    let numeric = site.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.');
    if labels.len() < 2 || numeric || site.contains(':') {
        return vec![site.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    for index in 0..labels.len().saturating_sub(1) {
        out.push(labels[index..].join("."));
    }
    out
}

fn collapse_space(text: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for ch in text.chars() {
        if is_space(ch as u8) && ch.is_ascii() {
            if !in_run {
                out.push(' ');
                in_run = true;
            }
        } else {
            out.push(ch);
            in_run = false;
        }
    }
    out
}

fn match_close_at(bytes: &[u8], start: usize, block: &[u8]) -> Option<usize> {
    if bytes.get(start) != Some(&b'<') {
        return None;
    }
    let mut pos = start + 1;
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'/') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    if bytes.len() - pos < block.len() {
        return None;
    }
    if bytes[pos..pos + block.len()].eq_ignore_ascii_case(block) {
        Some(pos + block.len())
    } else {
        None
    }
}

fn prompt_line(text: &str, block: &str) -> String {
    let collapsed = collapse_space(text);
    let bytes = collapsed.as_bytes();
    let block_bytes = block.as_bytes();
    let mut out = String::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if let Some(end) = match_close_at(bytes, index, block_bytes) {
            out.push_str("< /");
            out.push_str(block);
            index = end;
        } else {
            let ch = collapsed[index..].chars().next().unwrap();
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    js_trim(&out).to_string()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "normalizeSite" => {
            let trimmed_length = request
                .get("trimmedLength")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_length = request
                .get("maxLength")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let hostname = field_opt_str(&request, "hostname").ok_or_else(|| "invalidRequest".to_string())?;
            let value = if trimmed_length == 0.0 || trimmed_length > 2048.0 {
                None
            } else {
                hostname.and_then(|host| normalize_site(&host, max_length as usize))
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "sitesForHost" => {
            let site = field_opt_str(&request, "site").ok_or_else(|| "invalidRequest".to_string())?;
            let sites = sites_for_host(site.as_deref());
            let mut result = Map::new();
            result.insert(
                "sites".to_string(),
                Value::Array(sites.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "promptLine" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let block = field_str(&request, "block").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(prompt_line(text, block)));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_memory_sites_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_memory_sites_next(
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
