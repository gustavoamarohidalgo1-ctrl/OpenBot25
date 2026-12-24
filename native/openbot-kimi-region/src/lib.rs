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

fn skip_spaces(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn global_env() -> Map<String, Value> {
    let mut env = Map::new();
    env.insert(
        "KIMI_CODE_OAUTH_HOST".to_string(),
        Value::String("https://auth.kimi.ai".to_string()),
    );
    env.insert(
        "KIMI_CODE_BASE_URL".to_string(),
        Value::String("https://api.kimi.ai/coding/v1".to_string()),
    );
    env
}

fn config_matches(config: &str) -> bool {
    let bytes = config.as_bytes();
    let mut starts = vec![0usize];
    for index in 1..bytes.len() {
        if bytes[index - 1] == b'\n' || bytes[index - 1] == b'\r' {
            starts.push(index);
        }
    }
    let needle: &[u8] = b"https://api.kimi.ai/";
    for start in starts {
        let mut pos = skip_spaces(bytes, start);
        if !bytes[pos..].starts_with(b"base_url") {
            continue;
        }
        pos += "base_url".len();
        pos = skip_spaces(bytes, pos);
        if bytes.get(pos) != Some(&b'=') {
            continue;
        }
        pos = skip_spaces(bytes, pos + 1);
        if !matches!(bytes.get(pos), Some(b'"') | Some(b'\'')) {
            continue;
        }
        pos += 1;
        if bytes[pos..].starts_with(needle) {
            return true;
        }
    }
    false
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pythonCli" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            let bytes = version.as_bytes();
            let mut pos = 0usize;
            while pos < bytes.len() && is_space(bytes[pos]) {
                pos += 1;
            }
            let mut negative = false;
            if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
                negative = bytes[pos] == b'-';
                pos += 1;
            }
            let digits_start = pos;
            let mut value: i128 = 0;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                value = value.saturating_mul(10).saturating_add((bytes[pos] - b'0') as i128);
                pos += 1;
            }
            let result = if pos == digits_start {
                false
            } else {
                let signed = if negative { -value } else { value };
                signed < 2
            };
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        "loginEnv" => {
            let region = field_str(&request, "region").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if region == "global" {
                    Value::Object(global_env())
                } else {
                    Value::Object(Map::new())
                },
            );
            Ok(Value::Object(result))
        }
        "savedRegionEnv" => {
            let config = field_opt_str(&request, "config").ok_or_else(|| "invalidRequest".to_string())?;
            let matched = config.as_ref().is_some_and(|text| config_matches(text));
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if matched {
                    Value::Object(global_env())
                } else {
                    Value::Object(Map::new())
                },
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_kimi_region_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_kimi_region_next(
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
