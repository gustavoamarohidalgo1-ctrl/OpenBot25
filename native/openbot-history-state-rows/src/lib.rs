use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn parse_finite(text: &str) -> Option<f64> {
    let parsed: f64 = text.trim().parse().ok()?;
    if parsed.is_finite() {
        Some(parsed)
    } else {
        None
    }
}

fn history_state(rows: &[Value]) -> Result<Value, String> {
    let mut dev_text: Option<String> = None;
    let mut ino_text: Option<String> = None;
    let mut size_text: Option<String> = None;
    let mut mtime_text: Option<String> = None;
    let mut prefix_hash: Option<String> = None;
    let mut offset_text: Option<String> = None;
    let mut scan_hash: Option<String> = None;
    for row in rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let key = record
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let value = record
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        match key {
            "dev" => dev_text = Some(value),
            "ino" => ino_text = Some(value),
            "size" => size_text = Some(value),
            "mtime_ms" => mtime_text = Some(value),
            "prefix_hash" => prefix_hash = Some(value),
            "scan_offset" => offset_text = Some(value),
            "scan_hash" => scan_hash = Some(value),
            _ => {}
        }
    }
    let (dev_s, ino_s, size_s, mtime_s, offset_s) = match (dev_text, ino_text, size_text, mtime_text, offset_text) {
        (Some(a), Some(b), Some(c), Some(d), Some(e)) => (a, b, c, d, e),
        _ => {
            if prefix_hash.is_none() || scan_hash.is_none() {
                return Ok(Value::Null);
            }
            return Ok(Value::Null);
        }
    };
    if prefix_hash.is_none() || scan_hash.is_none() {
        return Ok(Value::Null);
    }
    let dev = match parse_finite(&dev_s) {
        Some(value) => value,
        None => return Ok(invalid_metadata()),
    };
    let ino = match parse_finite(&ino_s) {
        Some(value) => value,
        None => return Ok(invalid_metadata()),
    };
    let size = match parse_finite(&size_s) {
        Some(value) => value,
        None => return Ok(invalid_metadata()),
    };
    let mtime_ms = match parse_finite(&mtime_s) {
        Some(value) => value,
        None => return Ok(invalid_metadata()),
    };
    let scan_offset = match parse_finite(&offset_s) {
        Some(value) => value,
        None => return Ok(invalid_metadata()),
    };
    let mut out = Map::new();
    out.insert("dev".to_string(), Value::from(dev));
    out.insert("ino".to_string(), Value::from(ino));
    out.insert("size".to_string(), Value::from(size));
    out.insert("mtimeMs".to_string(), Value::from(mtime_ms));
    out.insert(
        "prefixHash".to_string(),
        Value::String(prefix_hash.unwrap_or_default()),
    );
    out.insert("scanOffset".to_string(), Value::from(scan_offset));
    out.insert(
        "scanHash".to_string(),
        Value::String(scan_hash.unwrap_or_default()),
    );
    Ok(Value::Object(out))
}

fn invalid_metadata() -> Value {
    let mut out = Map::new();
    out.insert("error".to_string(), Value::String("metadata".to_string()));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "historyStateRowsAll" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(history_state(rows)?)
        }
        "historyStateNumberAll" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            let stored = match parse_finite(text) {
                Some(number) => Value::from(number),
                None => Value::Null,
            };
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_history_state_rows_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_history_state_rows_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
