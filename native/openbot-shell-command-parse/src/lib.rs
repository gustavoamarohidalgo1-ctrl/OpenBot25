use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn strip_shell_wrapper(line: &str) -> String {
    let trimmed = line.trim();
    let bytes: Vec<char> = trimmed.chars().collect();
    let mut index = 0usize;
    let mut scan = 0usize;
    while scan < bytes.len() && !bytes[scan].is_whitespace() {
        scan += 1;
    }
    if scan > 0
        && scan < bytes.len()
        && let Some(slash) = bytes[..scan].iter().rposition(|character| *character == '/')
    {
        index = slash + 1;
    }
    let rest: String = bytes[index..].iter().collect();
    let shell_prefixes = ["bash", "zsh", "dash", "sh"];
    let mut after_shell: Option<usize> = None;
    for prefix in shell_prefixes {
        if let Some(stripped) = rest.strip_prefix(prefix) {
            after_shell = Some(rest.len() - stripped.len());
            break;
        }
    }
    let Some(mut cursor) = after_shell else {
        return trimmed.to_string();
    };
    let chars: Vec<char> = trimmed.chars().collect();
    cursor += index;
    if cursor >= chars.len() || !chars[cursor].is_whitespace() {
        return trimmed.to_string();
    }
    while cursor < chars.len() && chars[cursor].is_whitespace() {
        cursor += 1;
    }
    if cursor >= chars.len() || chars[cursor] != '-' {
        return trimmed.to_string();
    }
    cursor += 1;
    if cursor < chars.len() && chars[cursor] == 'l' {
        cursor += 1;
    }
    if cursor >= chars.len() || chars[cursor] != 'c' {
        return trimmed.to_string();
    }
    cursor += 1;
    while cursor < chars.len() && chars[cursor].is_whitespace() {
        cursor += 1;
    }
    if cursor < chars.len() && (chars[cursor] == '\'' || chars[cursor] == '"') {
        cursor += 1;
    }
    chars[cursor..].iter().collect()
}

fn split_parts(command: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = command.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '&' && index + 1 < chars.len() && chars[index + 1] == '&' {
            parts.push(current.clone());
            current.clear();
            index += 2;
            continue;
        }
        if chars[index] == '|' && index + 1 < chars.len() && chars[index + 1] == '|' {
            parts.push(current.clone());
            current.clear();
            index += 2;
            continue;
        }
        if chars[index] == ';' || chars[index] == '\n' {
            parts.push(current.clone());
            current.clear();
            index += 1;
            continue;
        }
        current.push(chars[index]);
        index += 1;
    }
    parts.push(current);
    parts
}

fn tokenize(part: &str) -> Vec<String> {
    let chars: Vec<char> = part.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        if chars[index] == '\'' || chars[index] == '"' {
            let quote = chars[index];
            let start = index;
            index += 1;
            while index < chars.len() && chars[index] != quote {
                index += 1;
            }
            if index < chars.len() {
                index += 1;
            }
            words.push(chars[start..index].iter().collect());
            continue;
        }
        let start = index;
        while index < chars.len() && !chars[index].is_whitespace() {
            index += 1;
        }
        words.push(chars[start..index].iter().collect());
    }
    words
}

fn is_assignment(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    for character in chars {
        if character == '=' {
            return true;
        }
        if !(character.is_ascii_alphanumeric() || character == '_') {
            return false;
        }
    }
    false
}

fn is_skipped_first(word: &str) -> bool {
    if word.starts_with('{') {
        return true;
    }
    let Some(rest) = word.strip_prefix('$') else {
        return false;
    };
    let mut end = 0usize;
    for character in rest.chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == ':' {
            end += character.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return false;
    }
    let tail = &rest[end..];
    tail.is_empty() || tail == "="
}

fn basename_of(word: &str) -> String {
    let cleaned: String = word.chars().filter(|character| *character != '\'' && *character != '"').collect();
    match cleaned.rfind('/') {
        Some(index) => cleaned[index + 1..].to_string(),
        None => cleaned,
    }
}

fn parse_command(line: &str, prefix_words: &[String], setup_programs: &[String]) -> Value {
    let command = strip_shell_wrapper(line);
    for part in split_parts(&command) {
        let before_pipe = match part.find('|') {
            Some(index) => &part[..index],
            None => &part,
        };
        let mut words = tokenize(before_pipe);
        while !words.is_empty() {
            let first = words[0].clone();
            if prefix_words.iter().any(|word| word == &first) || is_assignment(&first) {
                words.remove(0);
            } else {
                break;
            }
        }
        let first = words.first().cloned().unwrap_or_default();
        if is_skipped_first(&first) {
            continue;
        }
        let program = basename_of(&first);
        if program.is_empty() || setup_programs.iter().any(|word| word == &program.to_lowercase()) {
            continue;
        }
        let mut out = Map::new();
        out.insert("program".to_string(), Value::String(program));
        out.insert(
            "args".to_string(),
            Value::Array(
                words
                    .into_iter()
                    .skip(1)
                    .map(Value::String)
                    .collect::<Vec<Value>>(),
            ),
        );
        return Value::Object(out);
    }
    Value::Null
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "stripShellWrapper" => {
            let line = request
                .get("line")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(strip_shell_wrapper(line))
        }
        "splitShellParts" => {
            let command = request
                .get("command")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let parts = split_parts(command);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(parts.into_iter().map(Value::String).collect::<Vec<Value>>()),
            );
            Ok(Value::Object(result))
        }
        "tokenizeWords" => {
            let part = request
                .get("part")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let words = tokenize(part);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(words.into_iter().map(Value::String).collect::<Vec<Value>>()),
            );
            Ok(Value::Object(result))
        }
        "shellCommandParse" => {
            let line = request
                .get("line")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let collect = |key: &str| -> Result<Vec<String>, String> {
                let items = request
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut out: Vec<String> = Vec::new();
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err("invalidRequest".to_string());
                    };
                    out.push(text.to_string());
                }
                Ok(out)
            };
            let prefix_words = collect("prefixWords")?;
            let setup_programs = collect("setupPrograms")?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                parse_command(line, &prefix_words, &setup_programs),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_shell_command_parse_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_shell_command_parse_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
