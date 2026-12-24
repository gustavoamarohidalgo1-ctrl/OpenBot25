use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const FENCE: &str = "```";
const RESERVE: usize = FENCE.len() + 1;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn is_blank(text: &str) -> bool {
    text.bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
}

fn hard_split(line: &str, size: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut units = 0;
    for (index, ch) in line.char_indices() {
        let width = ch.len_utf16();
        if units > 0 && units + width > size {
            parts.push(&line[start..index]);
            start = index;
            units = 0;
        }
        units += width;
    }
    if start < line.len() {
        parts.push(&line[start..]);
    }
    parts
}

fn flush(current: &mut String, chunks: &mut Vec<String>, in_fence: bool) {
    if !is_blank(current) {
        if in_fence {
            current.push('\n');
            current.push_str(FENCE);
        }
        chunks.push(std::mem::take(current));
    }
    current.clear();
    if in_fence {
        current.push_str(FENCE);
    }
}

fn chunk_markdown(text: &str, limit: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_units = 0;
    let mut in_fence = false;
    for line in text.split('\n') {
        let stripped = line.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
        let toggles_fence = stripped.starts_with(FENCE);
        let after_line = in_fence != toggles_fence;
        let allowance = if after_line { RESERVE } else { 0 };
        let split_size = limit - allowance - if in_fence { RESERVE } else { 0 };
        let pieces = if line.len() > split_size {
            hard_split(line, split_size)
        } else {
            vec![line]
        };
        for (index, piece) in pieces.into_iter().enumerate() {
            let units = piece.encode_utf16().count();
            let mut newline = index == 0 && !current.is_empty();
            if current_units + usize::from(newline) + units + allowance > limit {
                flush(&mut current, &mut chunks, in_fence);
                current_units = current.len();
                newline = !current.is_empty();
            }
            if newline {
                current.push('\n');
                current_units += 1;
            }
            current.push_str(piece);
            current_units += units;
        }
        in_fence = after_line;
    }
    if !is_blank(&current) && (!in_fence || current != FENCE) {
        chunks.push(current);
    }
    if chunks.is_empty() {
        vec![String::new()]
    } else {
        chunks
    }
}

fn chunk_markdown_op(request: &Value) -> Result<Value, String> {
    let text = required_string(request, "text")?;
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if limit <= (RESERVE * 2) as i64 {
        return Err(invalid());
    }
    let chunks = chunk_markdown(&text, limit as usize);
    let mut result = Map::new();
    result.insert(
        "chunks".to_string(),
        Value::Array(chunks.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn mc_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn mc_op_hard_split(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let line = record.get("line").and_then(Value::as_str).unwrap_or("");
    let size = record
        .get("size")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(1) as usize;
    let parts = hard_split(line, size)
        .into_iter()
        .map(Value::from)
        .collect();
    mc_value_result(Value::Array(parts))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "hardSplit" => mc_op_hard_split(&request),
        "chunkMarkdown" => chunk_markdown_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_messaging_chunks_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_messaging_chunks_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
