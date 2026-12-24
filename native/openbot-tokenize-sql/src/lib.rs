use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn closing_quote(units: &[u16], start: usize, closing: u16) -> usize {
    let mut index = start + 1;
    while index < units.len() {
        if units[index] == closing {
            if index + 1 >= units.len() || units[index + 1] != closing {
                return index + 1;
            }
            index += 2;
            continue;
        }
        index += 1;
    }
    units.len()
}

fn without_if_not_exists(tokens: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for token in tokens {
        kept.push(token.clone());
        if kept.len() >= 3 {
            let tail = &kept[kept.len() - 3..];
            if tail[0] == "IF" && tail[1] == "NOT" && tail[2] == "EXISTS" {
                let new_len = kept.len() - 3;
                kept.truncate(new_len);
            }
        }
    }
    kept
}

fn tokenize_sql(sql: &str) -> Vec<String> {
    const OPERATORS: [&str; 8] = ["<=", ">=", "<>", "!=", "==", "||", "<<", ">>"];
    let units: Vec<u16> = sql.encode_utf16().collect();
    let decode = |from: usize, to: usize| -> String {
        if to <= from {
            String::new()
        } else {
            String::from_utf16_lossy(&units[from..to]).to_string()
        }
    };
    let mut tokens: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < units.len() {
        let unit = units[index];
        let character = char::from_u32(unit as u32).unwrap_or('\0');
        if character.is_whitespace() {
            index += 1;
            continue;
        }
        if unit == ('-' as u16) && index + 1 < units.len() && units[index + 1] == ('-' as u16) {
            let mut cursor = index;
            while cursor < units.len() && units[cursor] != '\n' as u16 {
                cursor += 1;
            }
            index = if cursor >= units.len() { units.len() } else { cursor + 1 };
            continue;
        }
        if unit == ('/' as u16) && index + 1 < units.len() && units[index + 1] == ('*' as u16) {
            let mut cursor = index + 2;
            let mut close: Option<usize> = None;
            while cursor + 1 < units.len() {
                if units[cursor] == ('*' as u16) && units[cursor + 1] == ('/' as u16) {
                    close = Some(cursor);
                    break;
                }
                cursor += 1;
            }
            index = close.map(|found| found + 2).unwrap_or(units.len());
            continue;
        }
        if unit == ('\'' as u16) {
            let end = closing_quote(&units, index, unit);
            tokens.push(decode(index, end));
            index = end;
            continue;
        }
        if unit == ('"' as u16) || unit == ('`' as u16) || unit == ('[' as u16) {
            let closing = if unit == ('[' as u16) { ']' as u16 } else { unit };
            let end = closing_quote(&units, index, closing);
            tokens.push(decode(index + 1, end.saturating_sub(1)).to_uppercase());
            index = end;
            continue;
        }
        let is_word_start = (unit < 128 && (unit as u8).is_ascii_alphabetic()) || unit == ('_' as u16);
        if is_word_start {
            let mut cursor = index + 1;
            while cursor < units.len() {
                let next = units[cursor];
                if (next < 128 && (next as u8).is_ascii_alphanumeric()) || next == ('_' as u16) || next == ('$' as u16) {
                    cursor += 1;
                } else {
                    break;
                }
            }
            tokens.push(decode(index, cursor).to_uppercase());
            index = cursor;
            continue;
        }
        if (unit < 128 && (unit as u8).is_ascii_digit()) {
            let mut cursor = index;
            while cursor < units.len() && (units[cursor] < 128 && (units[cursor] as u8).is_ascii_digit()) {
                cursor += 1;
            }
            if cursor < units.len()
                && units[cursor] == ('.' as u16)
                && cursor + 1 < units.len()
                && (units[cursor + 1] < 128 && (units[cursor + 1] as u8).is_ascii_digit())
            {
                cursor += 1;
                while cursor < units.len() && (units[cursor] < 128 && (units[cursor] as u8).is_ascii_digit()) {
                    cursor += 1;
                }
            }
            tokens.push(decode(index, cursor));
            index = cursor;
            continue;
        }
        let mut consumed = 1usize;
        let mut pushed: Option<String> = None;
        if index + 1 < units.len() {
            let pair = decode(index, index + 2);
            if OPERATORS.iter().any(|candidate| candidate == &pair.as_str()) {
                pushed = Some(pair);
                consumed = 2;
            }
        }
        tokens.push(pushed.unwrap_or_else(|| decode(index, index + 1)));
        index += consumed;
    }
    without_if_not_exists(&tokens)
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "tokenize" => {
            let sql = field_str(&request, "sql").ok_or_else(|| "invalidRequest".to_string())?;
            let tokens = tokenize_sql(sql);
            let values: Vec<Value> = tokens.iter().map(|token| Value::String(token.clone())).collect();
            string_result(Value::Array(values).to_string())
        }

        "withoutIfNotExists" => {
            let raw_tokens = request.get("tokens").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let tokens: Vec<String> = raw_tokens
                .iter()
                .filter_map(|token| token.as_str().map(|text| text.to_string()))
                .collect();
            if tokens.len() != raw_tokens.len() {
                return Err("invalidRequest".to_string());
            }
            let kept = without_if_not_exists(&tokens);
            let values: Vec<Value> = kept.iter().map(|token| Value::String(token.clone())).collect();
            string_result(Value::Array(values).to_string())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tokenize_sql_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tokenize_sql_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
