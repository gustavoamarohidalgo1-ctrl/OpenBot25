#[path = "../../openbot-native/src/utf16_text.rs"]
#[allow(dead_code)]
mod utf16_text;

use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use utf16_text::{is_js_space, js_trim};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_run_excluded(character: char) -> bool {
    is_js_space(character) || matches!(character, '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']')
}

fn run_end(text: &str, start: usize) -> usize {
    text[start..].find(is_run_excluded).map_or(text.len(), |offset| start + offset)
}

fn is_lookbehind(character: char) -> bool {
    is_js_space(character) || matches!(character, '"' | '\'' | '`' | '(' | '<' | '[' | '*')
}

fn prefix_len(bytes: &[u8], start: usize) -> Option<usize> {
    let first = *bytes.get(start)?;
    if first == b'~' && bytes.get(start + 1) == Some(&b'/') {
        return Option::Some(2);
    }
    if first == b'/' {
        return Option::Some(1);
    }
    if first.is_ascii_alphabetic()
        && bytes.get(start + 1) == Some(&b':')
        && matches!(bytes.get(start + 2), Some(b'/') | Some(b'\\'))
    {
        return Option::Some(3);
    }
    None
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Option::Some(byte - b'0'),
        b'a'..=b'f' => Option::Some(byte - b'a' + 10),
        b'A'..=b'F' => Option::Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn file_url_captures(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let needle = b"file://";
    let mut captures: Vec<String> = Vec::new();
    let mut index = 0;
    while index + needle.len() <= bytes.len() {
        if &bytes[index..index + needle.len()] == needle
            && bytes.get(index + needle.len()) == Some(&b'/')
        {
            let start = index + needle.len();
            let end = run_end(text, start);
            if end > start {
                captures.push(text[start..end].to_string());
                index = end;
                continue;
            }
        }
        index += 1;
    }
    captures
}

fn code_span_captures(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut captures: Vec<String> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'`'
            && let Option::Some(prefix) = prefix_len(bytes, index + 1)
        {
            let mut end = index + 1;
            while end < bytes.len() && bytes[end] != b'`' && bytes[end] != b'\n' {
                end += 1;
            }
            if end < bytes.len()
                && bytes[end] == b'`'
                && end - (index + 1) > prefix
            {
                captures.push(text[index + 1..end].to_string());
                index = end + 1;
                continue;
            }
        }
        index += 1;
    }
    captures
}

fn absolute_matches(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut matches: Vec<String> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if let Option::Some(prefix) = prefix_len(bytes, index)
            && text[..index].chars().next_back().is_none_or(is_lookbehind)
        {
            let start = index + prefix;
            let end = run_end(text, start);
            if end > start {
                matches.push(text[index..end].to_string());
                index = end;
                continue;
            }
        }
        index += 1;
    }
    matches
}

fn attachment_extension(path: &str) -> Option<String> {
    let basename = path.rsplit(['/', '\\']).next()?;
    let basename = js_trim(basename).to_ascii_lowercase();
    let dot = basename.rfind('.')?;
    if dot + 1 < basename.len() {
        Option::Some(basename[dot + 1..].to_string())
    } else {
        None
    }
}

fn add_path(paths: &mut Vec<String>, extensions: &[String], value: &str) {
    let trimmed = js_trim(value);
    let mut end = trimmed.len();
    while end > 0 && matches!(trimmed.as_bytes()[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?' | b'*') {
        end -= 1;
    }
    let path = &trimmed[..end];
    let extension = attachment_extension(path).unwrap_or_default();
    if extensions.iter().any(|candidate| candidate == &extension) && !paths.iter().any(|seen| seen == path) {
        paths.push(path.to_string());
    }
}

fn answer_file_paths(request: &Value) -> Result<Value, String> {
    let text = match request.get("text") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let extensions: Vec<String> = match request.get("extensions") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let mut paths: Vec<String> = Vec::new();
    for capture in file_url_captures(&text) {
        match percent_decode(&capture) {
            Some(decoded) => add_path(&mut paths, &extensions, &decoded),
            None => add_path(&mut paths, &extensions, &capture),
        }
    }
    for capture in code_span_captures(&text) {
        add_path(&mut paths, &extensions, &capture);
    }
    for matched in absolute_matches(&text) {
        add_path(&mut paths, &extensions, &matched);
    }
    let mut result = Map::new();
    result.insert(
        "paths".to_string(),
        Value::Array(paths.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "answerFilePaths" => answer_file_paths(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_answer_files_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_answer_files_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
