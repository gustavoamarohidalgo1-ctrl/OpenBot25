use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_seconds(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let mut index = 19;
    let mut millis: i64 = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return None;
        }
        let fraction = &text[start..(start + 3).min(index)];
        let mut padded = fraction.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_seconds: i64 = match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
            0
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let tz_hour = digits(index, 2)?;
            index += 2;
            let tz_minute = if bytes.get(index) == Some(&b':') {
                index += 1;
                digits(index, 2)?
            } else {
                digits(index, 2)?
            };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return None;
            }
            sign * (tz_hour * 3_600 + tz_minute * 60)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millis != 0) {
        return None;
    }
    let days = days_from_civil(year, month, 1) + (day - 1);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some((seconds * 1_000 + millis) as f64 / 1_000.0)
}

fn matches_history_filter(entry: &Map<String, Value>, filter: &Map<String, Value>) -> Result<bool, String> {
    let sent_at = entry.get("sentAt").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let author_name = entry.get("authorName").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let text = entry.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    if let Some(before) = filter.get("before").and_then(Value::as_str).filter(|item| !item.is_empty()) {
        let sent = parse_iso_seconds(sent_at).ok_or_else(|| "invalidRequest".to_string())?;
        let limit = parse_iso_seconds(before).ok_or_else(|| "invalidRequest".to_string())?;
        if sent >= limit {
            return Ok(false);
        }
    }
    let haystack = format!("{author_name}\n{text}").to_lowercase();
    let query = filter.get("query").and_then(Value::as_str).unwrap_or("");
    for word in query.split(is_js_space).filter(|word| !word.is_empty()).take(8) {
        if !haystack.contains(&word.to_lowercase()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn decode_files_op(request: &Value) -> Result<Value, String> {
    let text = request.get("json").and_then(Value::as_str).unwrap_or("").to_string();
    let finish_empty = || -> Result<Value, String> {
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String("[]".to_string()));
        Ok(Value::Object(out))
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return finish_empty();
    };
    let Some(items) = parsed.as_array() else {
        return finish_empty();
    };
    let mut files: Vec<Value> = Vec::new();
    for item in items {
        let Some(record) = item.as_object() else {
            continue;
        };
        let string_of = |key: &str| -> Option<String> {
            record.get(key).and_then(Value::as_str).map(|value| value.to_string())
        };
        let (Some(id), Some(name), Some(mime_type), Some(url)) = (
            string_of("id"),
            string_of("name"),
            string_of("mimeType"),
            string_of("url"),
        ) else {
            continue;
        };
        let Some(size) = record.get("size").and_then(Value::as_f64) else {
            continue;
        };
        let mut file = serde_json::json!({
            "id": id,
            "name": name,
            "mimeType": mime_type,
            "size": size,
            "url": url,
        });
        if let Some(path) = string_of("path") {
            if let Some(entry) = file.as_object_mut() {
                entry.insert("path".to_string(), Value::String(path));
            }
        }
        files.push(file);
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(Value::Array(files).to_string()));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("decodeFiles") {
        return decode_files_op(&Value::Object(record.clone()));
    }
    if record.get("op").and_then(Value::as_str) != Some("matchesHistoryFilter") {
        return Err("invalidRequest".to_string());
    }
    let entry = record.get("entry").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let filter = record.get("filter").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert("matches".to_string(), Value::Bool(matches_history_filter(entry, filter)?));
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_messaging_history_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_messaging_history_store_next(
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
