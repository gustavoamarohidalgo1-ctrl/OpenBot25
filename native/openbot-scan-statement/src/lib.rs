use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

const SEMI: usize = 0;
const OTHER: usize = 2;
const START: usize = 1;

const TRANSITIONS: [[usize; 8]; 8] = [
    [1, 0, 2, 3, 4, 2, 2, 2],
    [1, 1, 2, 3, 4, 2, 2, 2],
    [1, 2, 2, 2, 2, 2, 2, 2],
    [1, 3, 3, 2, 4, 2, 2, 2],
    [1, 4, 2, 2, 2, 4, 5, 2],
    [6, 5, 5, 5, 5, 5, 5, 5],
    [6, 6, 5, 5, 5, 5, 5, 7],
    [1, 7, 5, 5, 5, 5, 5, 5],
];

fn keyword_token(word: &str) -> usize {
    match word {
        "explain" => 3,
        "create" => 4,
        "temp" | "temporary" => 5,
        "trigger" => 6,
        "end" => 7,
        _ => OTHER,
    }
}

fn is_word_start(character: char) -> bool {
    character.is_ascii_alphabetic() || character == '_' || (character as u32) >= 0x80
}

fn is_word_part(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_' || character == '$' || (character as u32) >= 0x80
}

fn find_from(chars: &[char], needle: &str, from: usize) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() || from > chars.len() {
        return None;
    }
    let mut index = from;
    while index + needle_chars.len() <= chars.len() {
        if chars[index..index + needle_chars.len()] == needle_chars[..] {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn scan_statement(sql: &str) -> Value {
    let chars: Vec<char> = sql.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut depth: i64 = 0;
    let mut index = 0usize;
    let mut state = 0usize;
    let mut ended = false;
    let mut has_trailing = false;
    let mut placeholders: Option<i64> = Some(0);
    macro_rules! see {
        ($token:expr) => {{
            let token: usize = $token;
            if ended && token != SEMI {
                has_trailing = true;
            }
            state = TRANSITIONS[state][token];
            if state == START {
                ended = true;
            }
        }};
    }
    while index < chars.len() {
        let character = chars[index];
        if character == '?' {
            if placeholders.is_some() {
                let next_digit = chars.get(index + 1).is_some_and(|next| next.is_ascii_digit());
                placeholders = if next_digit { None } else { placeholders.map(|count| count + 1) };
            }
            see!(OTHER);
            index += 1;
            continue;
        }
        if character == ':' || character == '@' || character == '$' {
            placeholders = None;
        }
        if character == '-' && chars.get(index + 1) == Some(&'-') {
            match find_from(&chars, "\n", index) {
                Some(newline) => index = newline + 1,
                None => index = chars.len(),
            }
            continue;
        }
        if character == '/' && chars.get(index + 1) == Some(&'*') {
            match find_from(&chars, "*/", index + 2) {
                Some(end) => {
                    index = end + 2;
                    continue;
                }
                None => return unterminated_value(words, has_trailing),
            }
        }
        if (character == 'x' || character == 'X') && chars.get(index + 1) == Some(&'\'') {
            match find_from(&chars, "'", index + 2) {
                Some(end) => {
                    see!(OTHER);
                    index = end + 1;
                    continue;
                }
                None => return unterminated_value(words, has_trailing),
            }
        }
        if character == '\'' || character == '"' || character == '`' {
            index += 1;
            loop {
                match find_from(&chars, &character.to_string(), index) {
                    Some(end) => {
                        if chars.get(end + 1) == Some(&character) {
                            index = end + 2;
                            continue;
                        }
                        index = end + 1;
                        break;
                    }
                    None => return unterminated_value(words, has_trailing),
                }
            }
            see!(OTHER);
            continue;
        }
        if character == '[' {
            match find_from(&chars, "]", index + 1) {
                Some(end) => {
                    see!(OTHER);
                    index = end + 1;
                    continue;
                }
                None => return unterminated_value(words, has_trailing),
            }
        }
        if character == '(' {
            see!(OTHER);
            depth += 1;
            index += 1;
            continue;
        }
        if character == ')' {
            see!(OTHER);
            depth = (depth - 1).max(0);
            index += 1;
            continue;
        }
        if character == ';' {
            see!(SEMI);
            index += 1;
            continue;
        }
        if is_word_start(character) {
            let mut end = index;
            while end < chars.len() && is_word_part(chars[end]) {
                end += 1;
            }
            let word: String = chars[index..end].iter().collect::<String>().to_lowercase();
            see!(keyword_token(&word));
            if depth == 0 {
                words.push(word);
            }
            index = end;
            continue;
        }
        if !character.is_whitespace() {
            see!(OTHER);
        }
        index += 1;
    }
    scan_value(words, has_trailing, false, placeholders)
}

fn scan_value(words: Vec<String>, has_trailing: bool, unterminated: bool, placeholders: Option<i64>) -> Value {
    let mut out = Map::new();
    out.insert(
        "words".to_string(),
        Value::Array(words.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert("hasTrailingStatement".to_string(), Value::Bool(has_trailing));
    out.insert("unterminated".to_string(), Value::Bool(unterminated));
    out.insert(
        "placeholders".to_string(),
        match placeholders {
            Some(count) => Value::from(count),
            None => Value::Null,
        },
    );
    Value::Object(out)
}

fn unterminated_value(words: Vec<String>, has_trailing: bool) -> Value {
    scan_value(words, has_trailing, true, None)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "scanStatementAll" => {
            let sql = request
                .get("sql")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(scan_statement(sql))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_scan_statement_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_scan_statement_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
