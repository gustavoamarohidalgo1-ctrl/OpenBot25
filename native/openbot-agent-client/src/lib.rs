use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn boundary_before(bytes: &[u8], pos: usize) -> bool {
    pos == 0 || !is_word(bytes[pos - 1])
}

fn boundary_after(bytes: &[u8], pos: usize) -> bool {
    pos >= bytes.len() || !is_word(bytes[pos])
}

fn starts_ci(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
    pos + needle.len() <= bytes.len() && bytes[pos..pos + needle.len()].eq_ignore_ascii_case(needle)
}

fn find_cs(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > bytes.len() {
        return out;
    }
    for start in 0..=bytes.len() - needle.len() {
        if &bytes[start..start + needle.len()] == needle {
            out.push(start);
        }
    }
    out
}

fn find_ci(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > bytes.len() {
        return out;
    }
    for start in 0..=bytes.len() - needle.len() {
        if starts_ci(bytes, start, needle) {
            out.push(start);
        }
    }
    out
}

fn missing_claude(message: &str) -> bool {
    let bytes = message.as_bytes();
    let needle = b"No conversation found with session ID";
    find_cs(bytes, needle)
        .iter()
        .any(|start| boundary_before(bytes, *start) && boundary_after(bytes, start + needle.len()))
}

fn bun_processor(text: &str) -> bool {
    let bytes = text.as_bytes();
    let prefix = b"this cpu is missing ";
    for start in find_ci(bytes, prefix) {
        if !boundary_before(bytes, start) {
            continue;
        }
        let mut pos = start + prefix.len();
        let token_start = pos;
        while pos < bytes.len() && !is_space(bytes[pos]) {
            pos += 1;
        }
        if pos == token_start {
            continue;
        }
        if !starts_ci(bytes, pos, b" support") {
            continue;
        }
        pos += " support".len();
        if bytes.get(pos) == Some(&b',') {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b' ') {
            continue;
        }
        pos += 1;
        let agent_word_len = if starts_ci(bytes, pos, b"which") {
            5
        } else if starts_ci(bytes, pos, b"that") {
            4
        } else {
            continue;
        };
        pos += agent_word_len;
        if !starts_ci(bytes, pos, b" bun requires") {
            continue;
        }
        let end = pos + " bun requires".len();
        if boundary_after(bytes, end) {
            return true;
        }
    }
    false
}

fn compiled_processor(text: &str) -> bool {
    let bytes = text.as_bytes();
    let prefix = b"compiled with ";
    let suffix = b" enabled, but this feature is not available";
    for start in find_ci(bytes, prefix) {
        if !boundary_before(bytes, start) {
            continue;
        }
        let mut pos = start + prefix.len();
        let token_start = pos;
        while pos < bytes.len() && !is_space(bytes[pos]) {
            pos += 1;
        }
        if pos == token_start {
            continue;
        }
        if starts_ci(bytes, pos, suffix) && boundary_after(bytes, pos + suffix.len()) {
            return true;
        }
    }
    false
}

fn bounded_literal(bytes: &[u8], needle: &[u8]) -> bool {
    find_cs(bytes, needle)
        .iter()
        .any(|start| boundary_before(bytes, *start) && boundary_after(bytes, start + needle.len()))
}

fn kernel_reason(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    if bounded_literal(bytes, b"page-size.cc")
        || bounded_literal(bytes, b"Compile-time page size does not match")
    {
        return Some("error.provider.largeMemoryPages");
    }
    if bounded_literal(bytes, b"AF_INET6") || bounded_literal(bytes, b"enforce_kernel_ipv6_support") {
        return Some("error.provider.ipv6Missing");
    }
    None
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "compaction" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            let value: Option<&str> = match provider {
                "claude" => Some("native"),
                "acp" => Some("unsupported"),
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, |text| Value::String(text.to_string())),
            );
            Ok(Value::Object(result))
        }
        "missingClaudeSession" => {
            let message = field_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(missing_claude(message)));
            Ok(Value::Object(result))
        }
        "missingProcessor" => {
            let output = field_str(&request, "output").ok_or_else(|| "invalidRequest".to_string())?;
            let illegal = request
                .get("illegalInstruction")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let result = bun_processor(output) || (illegal && compiled_processor(output));
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        "kernelReason" => {
            let output = field_str(&request, "output").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                kernel_reason(output).map_or(Value::Null, |key| Value::String(key.to_string())),
            );
            Ok(Value::Object(result))
        }
        "exitDetail" => {
            let message = field_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            let redacted = match request.get("redactedDetail") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let value: Option<String> = redacted
                .map(|text| format!("{message} {}", text.chars().take(300).collect::<String>()));
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_client_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_client_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
