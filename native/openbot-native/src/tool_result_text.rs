use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn collect_parts(value: &Value, keys: &[&str], depth: usize, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_parts(item, keys, depth + 1, out);
            }
        }
        Value::Object(map) => {
            for key in keys {
                let mut nested = Vec::new();
                if let Some(child) = map.get(*key) {
                    collect_parts(child, keys, depth + 1, &mut nested);
                }
                if !nested.is_empty() {
                    out.extend(nested);
                    return;
                }
            }
        }
        _ => {}
    }
}

fn trimmed_error(part: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(part).ok()?;
    let trimmed = parsed.get("error")?.as_str()?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn reported_error(part: &str, limit: usize) -> String {
    if part.chars().count() <= limit || !part.starts_with('{') {
        return part.to_string();
    }
    trimmed_error(part).unwrap_or_else(|| part.to_string())
}

fn bounded_truncate(text: &str, tail: bool, limit: usize) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return if text.is_empty() {
            None
        } else {
            Some(text.to_string())
        };
    }
    let keep = limit.saturating_sub(1);
    if tail {
        let start = chars.len().saturating_sub(keep);
        let body: String = chars[start..].iter().collect();
        Some(format!("\u{2026}{body}"))
    } else {
        let body: String = chars[..keep.min(chars.len())].iter().collect();
        Some(format!("{body}\u{2026}"))
    }
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "resultParts" => {
            let value = request.get("value")?;
            let keys: Vec<&str> = request
                .get("keys")?
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?;
            let mut parts = Vec::new();
            collect_parts(value, &keys, 0, &mut parts);
            Some(json!({ "parts": parts }))
        }
        "reportedError" => {
            let part = request.get("part")?.as_str()?;
            let limit = request.get("limit")?.as_u64()? as usize;
            Some(json!({ "value": reported_error(part, limit) }))
        }
        "boundedTruncate" => {
            let text = request.get("text")?.as_str()?;
            let tail = request.get("tail")?.as_bool()?;
            let limit = request.get("limit")?.as_u64()? as usize;
            Some(json!({ "value": bounded_truncate(text, tail, limit) }))
        }
        "catalogNamesJoin" => {
            let names: Vec<&str> = request
                .get("names")?
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?;
            Some(json!({ "value": names.join(", ") }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_tool_result_text_v1(input: *const c_char) -> *mut c_char {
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
    fn collects_nested_result_parts_from_first_matching_key() {
        let res = handle(&json!({
            "op": "resultParts",
            "keys": ["error", "contentItems", "output"],
            "value": {
                "contentItems": [{ "text": " first " }, { "text": "second" }],
                "output": "ignored"
            }
        }))
        .unwrap();
        assert_eq!(res["parts"], json!(["ignored"]));

        let res2 = handle(&json!({
            "op": "resultParts",
            "keys": ["error", "contentItems", "text", "output"],
            "value": {
                "contentItems": [{ "text": " first " }, { "text": "second" }],
                "output": "ignored"
            }
        }))
        .unwrap();
        assert_eq!(res2["parts"], json!(["first", "second"]));
    }

    #[test]
    fn extracts_reported_error_when_json_exceeds_limit() {
        let long_json = format!("{{\"error\":\"boom\",\"padding\":\"{}\"}}", "x".repeat(100));
        let res = handle(&json!({
            "op": "reportedError",
            "part": long_json,
            "limit": 20
        }))
        .unwrap();
        assert_eq!(res["value"], "boom");
    }

    #[test]
    fn truncates_head_and_tail_with_ellipsis() {
        let head = handle(&json!({
            "op": "boundedTruncate",
            "text": "abcdefghij",
            "tail": false,
            "limit": 5
        }))
        .unwrap();
        assert_eq!(head["value"], "abcd…");

        let tail = handle(&json!({
            "op": "boundedTruncate",
            "text": "abcdefghij",
            "tail": true,
            "limit": 5
        }))
        .unwrap();
        assert_eq!(tail["value"], "…ghij");
    }
}
