use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn cut_end(text: &str, limit: usize) -> (i64, String) {
    let total_utf16: usize = text.encode_utf16().count();
    if total_utf16 <= limit {
        return (-1, String::new());
    }
    let mut utf16_used = 0usize;
    let mut byte_end = 0usize;
    for (byte_index, ch) in text.char_indices() {
        let len16 = ch.len_utf16();
        if utf16_used + len16 > limit {
            break;
        }
        utf16_used += len16;
        byte_end = byte_index + ch.len_utf8();
    }
    (utf16_used as i64, text[..byte_end].to_string())
}

fn json_char_len(ch: char) -> usize {
    match ch {
        '"' | '\\' | '\u{08}' | '\u{09}' | '\u{0a}' | '\u{0c}' | '\u{0d}' => 2,
        '\u{00}'..='\u{1f}' => 6,
        _ => ch.len_utf16(),
    }
}

fn json_string_fit(text: &str, limit: usize) -> usize {
    let mut utf16_len = 0usize;
    let mut json_len = 2usize;
    for ch in text.chars() {
        let next_json = json_len + json_char_len(ch);
        if next_json > limit {
            break;
        }
        json_len = next_json;
        utf16_len += ch.len_utf16();
    }
    utf16_len.max(1)
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "cutEnd" => {
            let text = request.get("text")?.as_str()?;
            let limit = usize::try_from(request.get("limit")?.as_u64()?).ok()?;
            let quoted = request.get("quoted").and_then(Value::as_bool) == Some(true);
            let (end, cut) = cut_end(text, if quoted { json_string_fit(text, limit) } else { limit });
            Some(json!({ "end": end, "cut": cut }))
        }
        "jsonStringFit" => {
            let text = request.get("text")?.as_str()?;
            let limit = usize::try_from(request.get("limit")?.as_u64()?).ok()?;
            Some(json!({ "value": json_string_fit(text, limit) }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_model_text_limit_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_utf8_and_surrogate_pairs_on_valid_boundaries() {
        assert_eq!(
            handle(&json!({ "op": "cutEnd", "text": "café🚀ok", "limit": 5 })).unwrap(),
            json!({ "end": 4, "cut": "café" })
        );
        assert_eq!(
            handle(&json!({ "op": "cutEnd", "text": "ok", "limit": 5 })).unwrap(),
            json!({ "end": -1, "cut": "" })
        );
    }

    #[test]
    fn fits_json_escaped_and_utf8_strings_within_limit() {
        assert_eq!(
            handle(&json!({ "op": "jsonStringFit", "text": "a\"b\nc", "limit": 7 })).unwrap(),
            json!({ "value": 3 })
        );
        assert_eq!(
            handle(&json!({ "op": "jsonStringFit", "text": "café", "limit": 5 })).unwrap(),
            json!({ "value": 3 })
        );
    }
}
