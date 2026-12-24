use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}


fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn trim_js(text: &str) -> &str {
    text.trim_matches(|character| is_js_whitespace(character))
}

fn is_no_update(text: &str) -> bool {
    let answer = trim_js(text);
    answer == "[[no-update]]" || answer.to_lowercase() == "[silent]"
}

fn kept(
    item_type: Option<&str>,
    text: &str,
    has_attachments: bool,
    has_image: bool,
    has_video: bool,
) -> bool {
    let work_note = matches!(item_type, Some("commentary") | Some("plan") | Some("subagents"));
    let is_text = !work_note
        && item_type != Some("question_prompt")
        && !has_attachments
        && !has_image
        && !has_video;
    is_text && !trim_js(text).is_empty() && !is_no_update(text)
}



fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}



fn kq_op_writes_no_answer(request: &Value) -> Result<Value, String> {
    let flags = request
        .get("flags")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let all = flags.iter().all(|entry| entry.get("ok") == Some(&Value::Bool(true)));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(all));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "writesNoAnswer" => kq_op_writes_no_answer(&request),
        "keptQuiet" => {
            let item_type = field_opt_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let has_attachments = field_bool(&request, "hasAttachments").ok_or_else(|| "invalidRequest".to_string())?;
            let has_image = field_bool(&request, "hasImageGeneration").ok_or_else(|| "invalidRequest".to_string())?;
            let has_video = field_bool(&request, "hasVideoGeneration").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(kept(item_type, text, has_attachments, has_image, has_video))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_kept_quiet_answer_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_kept_quiet_answer_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
