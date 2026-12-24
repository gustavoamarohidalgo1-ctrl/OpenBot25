use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const MAX_RUNS: u32 = 16;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn last_eight(id: &str) -> &str {
    let bytes = id.as_bytes();
    if bytes.len() >= 8 {
        &id[bytes.len() - 8..]
    } else {
        id
    }
}

fn head(id: &str) -> &str {
    let bytes = id.as_bytes();
    if bytes.len() > 8 {
        &id[..bytes.len() - 8]
    } else {
        ""
    }
}

fn parse_hex_tail(tail: &str) -> u32 {
    let bytes = tail.as_bytes();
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
    while pos < bytes.len() {
        let Some(digit) = (bytes[pos] as char).to_digit(16) else {
            break;
        };
        value = value * 16 + digit as i128;
        pos += 1;
    }
    if pos == digits_start {
        return 0;
    }
    let signed = if negative { -value } else { value };
    signed.rem_euclid(1 << 32) as u32
}

fn with_run(id: &str, run: u32) -> String {
    let tail = parse_hex_tail(last_eight(id));
    format!("{}{:08x}", head(id), tail ^ run)
}

fn str_array<'a>(value: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let items = value.get(key)?.as_array()?;
    let mut out: Vec<&'a str> = Vec::new();
    for item in items {
        out.push(item.as_str()?);
    }
    Some(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "untaken" => {
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
            let taken = str_array(&request, "taken").ok_or_else(|| "invalidRequest".to_string())?;
            let mut found: Option<String> = None;
            for run_index in 0..=MAX_RUNS {
                let candidate = if run_index == 0 {
                    id.to_string()
                } else {
                    with_run(id, run_index)
                };
                if !taken.contains(&candidate.as_str()) {
                    found = Some(candidate);
                    break;
                }
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "origins" => {
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
            let tail = last_eight(id);
            let all_hex = tail.len() == 8 && tail.bytes().all(|byte| byte.is_ascii_hexdigit());
            let origins: Vec<String> = if all_hex {
                let mut out = vec![id.to_string()];
                for run_index in 1..=MAX_RUNS {
                    out.push(with_run(id, run_index));
                }
                out
            } else {
                vec![id.to_string()]
            };
            let mut result = Map::new();
            result.insert(
                "ids".to_string(),
                Value::Array(origins.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_message_run_ids_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_message_run_ids_next(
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
