use crate::js_text::take_utf16;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pageUrl" => {
            let url = field_str(&request, "url").ok_or_else(invalid)?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
                .ok_or_else(invalid)? as usize;
            let base = match url.find('#') {
                Some(hash) => &url[..hash],
                None => url,
            };
            string_result(take_utf16(base, limit).to_string())
        }
        "pagePins" => {
            let url = field_str(&request, "url").ok_or_else(invalid)?;
            let notes = request
                .get("notes")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut pins = Vec::new();
            for (index, note) in notes.iter().enumerate() {
                let Some(record) = note.as_object() else {
                    continue;
                };
                if record.get("url").and_then(Value::as_str) != Some(url) {
                    continue;
                }
                let mut pin = Map::new();
                pin.insert(
                    "id".to_string(),
                    Value::String(record.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string()),
                );
                pin.insert("number".to_string(), Value::from(index as u64 + 1));
                pin.insert(
                    "text".to_string(),
                    Value::String(record.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string()),
                );
                pin.insert(
                    "selector".to_string(),
                    Value::String(record.get("selector").and_then(Value::as_str).ok_or_else(invalid)?.to_string()),
                );
                pins.push(Value::Object(pin));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(pins));
            Ok(Value::Object(result))
        }
        "applyEvents" => {
            let events = request
                .get("events")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut notes: Vec<Value> = request
                .get("notes")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(invalid)?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
                .ok_or_else(invalid)? as usize;
            let mut stopped = false;
            for event in events {
                let Some(record) = event.as_object() else {
                    return Err(invalid());
                };
                match record.get("kind").and_then(Value::as_str) {
                    Some("stop") => stopped = true,
                    Some("remove") => {
                        let id = record.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
                        notes.retain(|note| note.get("id").and_then(Value::as_str) != Some(id));
                    }
                    Some("save") => {
                        let note = record.get("note").cloned().ok_or_else(invalid)?;
                        let note_id = note.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
                        match notes.iter().position(|existing| existing.get("id").and_then(Value::as_str) == Some(note_id)) {
                            Some(position) => notes[position] = note,
                            None => {
                                if notes.len() < limit {
                                    notes.push(note);
                                }
                            }
                        }
                    }
                    _ => return Err(invalid()),
                }
            }
            let mut result = Map::new();
            result.insert("notes".to_string(), Value::Array(notes));
            result.insert("stopped".to_string(), Value::Bool(stopped));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_element_notes_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
