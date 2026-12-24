use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("foldMemoryText") => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut folded = String::new();
            let mut pending_space = false;
            for ch in text.chars() {
                let mapped = match ch {
                    '\u{2018}'..='\u{201F}' | '"' | '`' => '\'',
                    '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
                    ch if ch.is_whitespace() => {
                        pending_space = true;
                        continue;
                    }
                    other => other,
                };
                if pending_space && !folded.is_empty() {
                    folded.push(' ');
                }
                pending_space = false;
                folded.push(mapped);
            }
            let lowered = folded.to_lowercase();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(lowered));
            Ok(Value::Object(result))
        }
        Some("onlySimilarIndex") => {
            let folded_target = record
                .get("foldedTarget")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let folded_entries = record
                .get("foldedEntries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let matches: Vec<usize> = folded_entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.as_str() == Some(folded_target))
                .map(|(index, _)| index)
                .collect();
            let mut result = Map::new();
            result.insert(
                "index".to_string(),
                if matches.len() == 1 {
                    Value::from(matches[0] as u64)
                } else {
                    Value::Null
                },
            );
            Ok(Value::Object(result))
        }
        Some("clampSearchLimit") => {
            let present = record.get("present").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            if !present {
                result.insert("value".to_string(), Value::Null);
            } else {
                let value = record.get("value").and_then(Value::as_i64).ok_or_else(invalid)?;
                result.insert("value".to_string(), Value::from(value.clamp(1, 10)));
            }
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_memory_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_memory_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
