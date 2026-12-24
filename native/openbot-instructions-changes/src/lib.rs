use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn string_array(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn bool_result(name: &str, value: bool) -> Value {
    let mut result = Map::new();
    result.insert(name.to_string(), Value::Bool(value));
    Value::Object(result)
}

fn normalize_posix(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            _ => parts.push(segment),
        }
    }
    if parts.is_empty() {
        return if absolute { "/".to_string() } else { ".".to_string() };
    }
    format!("{}{}", if absolute { "/" } else { "" }, parts.join("/"))
}

fn resolve_posix(workspace: &str, target: &str) -> String {
    if target.starts_with('/') {
        normalize_posix(target)
    } else {
        normalize_posix(&format!("{workspace}/{target}"))
    }
}

fn unquote(word: &str) -> &str {
    let without_head = match word.as_bytes().first() {
        Some(b'"') | Some(b'\'') => &word[1..],
        _ => word,
    };
    match without_head.as_bytes().last() {
        Some(b'"') | Some(b'\'') => &without_head[..without_head.len() - 1],
        _ => without_head,
    }
}

struct InstructionFiles {
    workspace: String,
    files: Vec<String>,
}

impl InstructionFiles {
    fn contains(&self, word: &str) -> bool {
        !word.is_empty()
            && self
                .files
                .contains(&resolve_posix(&self.workspace, unquote(word)))
    }
}

fn split_command_parts(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if (bytes[index] == b'&' && bytes.get(index + 1) == Some(&b'&'))
            || (bytes[index] == b'|' && bytes.get(index + 1) == Some(&b'|'))
        {
            parts.push(line[start..index].to_string());
            index += 2;
            start = index;
        } else if matches!(bytes[index], b';' | b'|' | b'\n') {
            parts.push(line[start..index].to_string());
            index += 1;
            start = index;
        } else {
            index += 1;
        }
    }
    parts.push(line[start..].to_string());
    parts
}

fn redirect_targets(part: &str) -> Vec<String> {
    let bytes = part.as_bytes();
    let mut targets: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'>' {
            index += 1;
            continue;
        }
        let mut cursor = index + 1;
        if bytes.get(cursor) == Some(&b'>') {
            cursor += 1;
        }
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
            cursor += 1;
        }
        let start = cursor;
        while cursor < bytes.len()
            && !matches!(bytes[cursor], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b';' | b'&' | b'|')
        {
            cursor += 1;
        }
        if cursor > start {
            targets.push(part[start..cursor].to_string());
        }
        index = cursor.max(index + 1);
    }
    targets
}

fn words_of(part: &str) -> Vec<String> {
    let head = match part.find('>') {
        Some(position) => &part[..position],
        None => part,
    };
    head.split_whitespace().map(str::to_string).collect()
}

fn is_in_place_edit(words: &[String]) -> bool {
    // sed/perl with a later -i style flag word.
    for (position, word) in words.iter().enumerate() {
        let lower = word.to_lowercase();
        if (lower == "sed" || lower == "perl") && position + 1 < words.len() {
            for later in &words[position + 1..] {
                if is_in_place_flag(later) {
                    return true;
                }
            }
        }
        if matches!(lower.as_str(), "tee" | "set-content" | "add-content" | "out-file")
            && position + 1 < words.len()
        {
            return true;
        }
    }
    false
}

fn is_in_place_flag(word: &str) -> bool {
    let lower = word.to_lowercase();
    if lower.starts_with("-in-place") {
        return true;
    }
    let Some(rest) = lower.strip_prefix('-') else { return false };
    let mut seen_letter = false;
    for ch in rest.chars() {
        if !ch.is_ascii_alphabetic() {
            break;
        }
        seen_letter = true;
        if ch == 'i' {
            return true;
        }
    }
    let _ = seen_letter;
    false
}

fn is_move_or_copy(words: &[String]) -> bool {
    words.iter().take(words.len().saturating_sub(1)).any(|word| {
        matches!(
            word.to_lowercase().as_str(),
            "mv" | "cp" | "move-item" | "copy-item"
        )
    })
}

fn writes_instruction_file(request: &Value) -> Result<Value, String> {
    let line = required_string(request, "line")?;
    let workspace = required_string(request, "workspace")?;
    let files = string_array(request, "files")?;
    let instruction_files = InstructionFiles { workspace, files };
    let mut writes = false;
    for part in split_command_parts(&line) {
        if redirect_targets(&part)
            .iter()
            .any(|target| instruction_files.contains(target))
        {
            writes = true;
            break;
        }
        let words = words_of(&part);
        if is_in_place_edit(&words) {
            if words.iter().any(|word| instruction_files.contains(word)) {
                writes = true;
                break;
            }
            continue;
        }
        if is_move_or_copy(&words)
            && instruction_files.contains(words.last().map(String::as_str).unwrap_or_default())
        {
            writes = true;
            break;
        }
    }
    Ok(bool_result("writes", writes))
}

fn basename_posix(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(position) => &trimmed[position + 1..],
        None => trimmed,
    }
}

fn names_instruction_file(request: &Value) -> Result<Value, String> {
    let path = required_string(request, "path")?;
    let names = string_array(request, "names")?;
    let base = basename_posix(&path).to_lowercase();
    let named = names.iter().any(|name| name.to_lowercase() == base);
    Ok(bool_result("names", named))
}

fn undoable_change(request: &Value) -> Result<Value, String> {
    let before = required_string(request, "before")?;
    let after = required_string(request, "after")?;
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let limit = usize::try_from(limit).map_err(|_| invalid())?;
    Ok(bool_result(
        "undoable",
        before.len() <= limit && after.len() <= limit,
    ))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "writesInstructionFile" => writes_instruction_file(&request),
        "namesInstructionFile" => names_instruction_file(&request),
        "undoableChange" => undoable_change(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_instructions_changes_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_instructions_changes_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
