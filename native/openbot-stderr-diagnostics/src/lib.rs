use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const ESC: u8 = 0x1b;

#[derive(Clone)]
struct Undecided {
    open: usize,
    at: usize,
    newline: bool,
    indented: bool,
}

struct State {
    pending: Vec<u8>,
    cursor: usize,
    depth: i64,
    in_string: bool,
    escaped: bool,
    inspect: bool,
    quote: u8,
    undecided: Option<Undecided>,
    dropping: bool,
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn cut_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

fn over_limit(pending: &[u8], limit: i64) -> bool {
    pending.len() as i64 > limit
        && String::from_utf8_lossy(pending).encode_utf16().count() as i64 > limit
}

fn try_escape(bytes: &[u8], at: usize) -> Option<usize> {
    if at + 1 >= bytes.len() {
        return None;
    }
    let next = bytes[at + 1];
    if next == b'[' {
        let mut index = at + 2;
        while index < bytes.len() && (bytes[index].is_ascii_digit() || matches!(bytes[index], b';' | b'?')) {
            index += 1;
        }
        while index < bytes.len() && (0x20..=0x2f).contains(&bytes[index]) {
            index += 1;
        }
        if index < bytes.len() && (0x40..=0x7e).contains(&bytes[index]) {
            return Some(index + 1);
        }
        return None;
    }
    if next == b']' {
        let mut index = at + 2;
        while index < bytes.len() && bytes[index] != 0x07 && bytes[index] != ESC {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == 0x07 {
            return Some(index + 1);
        }
        if index + 1 < bytes.len() && bytes[index] == ESC && bytes[index + 1] == b'\\' {
            return Some(index + 2);
        }
        return Some(at + 2);
    }
    if (0x40..=0x5a).contains(&next) || next == 0x5c || (0x5d..=0x5f).contains(&next) {
        return Some(at + 2);
    }
    None
}

fn ansi_strip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == ESC {
            match try_escape(bytes, index) {
                Some(end) => {
                    index = end;
                    continue;
                }
                None => {
                    out.push(ESC);
                    index += 1;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn emit_record(record: &[u8], emitted: &mut Vec<String>) {
    let stripped = ansi_strip(record);
    emitted.push(js_trim(&String::from_utf8_lossy(&stripped)).to_string());
}

fn reset_scan(state: &mut State) {
    state.cursor = 0;
    state.depth = 0;
    state.in_string = false;
    state.escaped = false;
    state.inspect = false;
    state.undecided = None;
}

fn take_record(state: &mut State, end: usize, emitted: &mut Vec<String>) {
    if !state.dropping {
        let record: Vec<u8> = state.pending[..end].to_vec();
        emit_record(&record, emitted);
    }
    state.dropping = false;
    state.pending.drain(..=end);
    reset_scan(state);
}

fn decide_undecided(state: &mut State) -> bool {
    let Some(mut held) = state.undecided.clone() else {
        return false;
    };
    while held.at < state.pending.len() {
        let ch = state.pending[held.at];
        if ch == b'\n' {
            held.newline = true;
            held.indented = false;
            held.at += 1;
            continue;
        }
        if ch == b' ' || ch == b'\t' {
            if held.newline && held.at > 0 && state.pending[held.at - 1] == b'\n' {
                held.indented = true;
            }
            held.at += 1;
            continue;
        }
        if ch == b'\r' {
            held.at += 1;
            continue;
        }
        state.undecided = None;
        state.cursor = held.open + 1;
        if ch == b'"' || ch == b'{' || ch == b'[' {
            state.depth = 1;
        } else if held.indented && ch != b'}' && ch != b']' {
            state.depth = 1;
            state.inspect = true;
        }
        return true;
    }
    state.undecided = Some(held);
    false
}

fn scan(state: &mut State, emitted: &mut Vec<String>) {
    loop {
        if state.undecided.is_some() {
            if !decide_undecided(state) {
                return;
            }
            continue;
        }
        if state.cursor >= state.pending.len() {
            return;
        }
        let ch = state.pending[state.cursor];
        if state.depth > 0 && state.inspect && ch == b'\n' {
            let Some(next) = state.pending.get(state.cursor + 1).copied() else {
                return;
            };
            state.in_string = false;
            state.escaped = false;
            if next != b' ' && next != b'\t' && next != b'}' && next != b']' {
                let end = state.cursor;
                take_record(state, end, emitted);
                continue;
            }
            state.cursor += 1;
            continue;
        }
        if state.depth > 0 {
            if state.in_string {
                if state.escaped {
                    state.escaped = false;
                } else if ch == b'\\' {
                    state.escaped = true;
                } else if ch == state.quote {
                    state.in_string = false;
                }
            } else if ch == b'"' || (state.inspect && (ch == b'\'' || ch == b'`')) {
                state.in_string = true;
                state.quote = ch;
            } else if ch == b'{' || ch == b'[' {
                state.depth += 1;
            } else if ch == b'}' || ch == b']' {
                state.depth -= 1;
                if state.depth == 0 {
                    state.inspect = false;
                }
            }
            state.cursor += 1;
            continue;
        }
        if ch == b'\n' {
            let end = state.cursor;
            take_record(state, end, emitted);
            continue;
        }
        if ch == b'{' || ch == b'[' {
            state.undecided = Some(Undecided {
                open: state.cursor,
                at: state.cursor + 1,
                newline: false,
                indented: false,
            });
            continue;
        }
        state.cursor += 1;
    }
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_i64(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn state_from(value: &Value) -> Result<State, String> {
    let pending = field_str(value, "pending").ok_or_else(|| "invalidRequest".to_string())?;
    let cursor_i = field_i64(value, "cursor").ok_or_else(|| "invalidRequest".to_string())?;
    let depth = field_i64(value, "depth").ok_or_else(|| "invalidRequest".to_string())?;
    if cursor_i < 0 || depth < 0 || cursor_i as usize > pending.len() {
        return Err("invalidRequest".to_string());
    }
    let quote_text = field_str(value, "quote").ok_or_else(|| "invalidRequest".to_string())?;
    let quote_bytes = quote_text.as_bytes();
    if quote_bytes.len() != 1 {
        return Err("invalidRequest".to_string());
    }
    let undecided = match value.get("undecided") {
        Some(Value::Null) | None => None,
        Some(raw) => {
            let open = field_i64(raw, "open").ok_or_else(|| "invalidRequest".to_string())?;
            let at = field_i64(raw, "at").ok_or_else(|| "invalidRequest".to_string())?;
            if open < 0 || at < 0 {
                return Err("invalidRequest".to_string());
            }
            Some(Undecided {
                open: open as usize,
                at: at as usize,
                newline: field_bool(raw, "newline").ok_or_else(|| "invalidRequest".to_string())?,
                indented: field_bool(raw, "indented").ok_or_else(|| "invalidRequest".to_string())?,
            })
        }
    };
    Ok(State {
        pending: pending.as_bytes().to_vec(),
        cursor: cursor_i as usize,
        depth,
        in_string: field_bool(value, "inString").ok_or_else(|| "invalidRequest".to_string())?,
        escaped: field_bool(value, "escaped").ok_or_else(|| "invalidRequest".to_string())?,
        inspect: field_bool(value, "inspect").ok_or_else(|| "invalidRequest".to_string())?,
        quote: quote_bytes[0],
        undecided,
        dropping: field_bool(value, "dropping").ok_or_else(|| "invalidRequest".to_string())?,
    })
}

fn state_to_value(state: &State, emitted: &[String]) -> Value {
    let mut result = Map::new();
    result.insert(
        "pending".to_string(),
        Value::String(String::from_utf8_lossy(&state.pending).into_owned()),
    );
    result.insert("cursor".to_string(), Value::Number(state.cursor.into()));
    result.insert("depth".to_string(), Value::Number(state.depth.into()));
    result.insert("inString".to_string(), Value::Bool(state.in_string));
    result.insert("escaped".to_string(), Value::Bool(state.escaped));
    result.insert("inspect".to_string(), Value::Bool(state.inspect));
    result.insert(
        "quote".to_string(),
        Value::String((state.quote as char).to_string()),
    );
    result.insert(
        "undecided".to_string(),
        match &state.undecided {
            None => Value::Null,
            Some(held) => {
                let mut raw = Map::new();
                raw.insert("open".to_string(), Value::Number(held.open.into()));
                raw.insert("at".to_string(), Value::Number(held.at.into()));
                raw.insert("newline".to_string(), Value::Bool(held.newline));
                raw.insert("indented".to_string(), Value::Bool(held.indented));
                Value::Object(raw)
            }
        },
    );
    result.insert("dropping".to_string(), Value::Bool(state.dropping));
    result.insert(
        "emitted".to_string(),
        Value::Array(emitted.iter().map(|entry| Value::String(entry.clone())).collect()),
    );
    Value::Object(result)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "shortenDiagnostic" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())? as usize;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(cut_utf16(text, limit).to_string()));
            Ok(Value::Object(result))
        }
        "stripAnsi" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let bytes = text.as_bytes();
            let mut out: Vec<u8> = Vec::new();
            let mut index = 0usize;
            while index < bytes.len() {
                if bytes[index] == ESC {
                    let next = bytes.get(index + 1).copied();
                    match next {
                        Some(b'[') => {
                            let mut cursor = index + 2;
                            while cursor < bytes.len() && (0x30..=0x3f).contains(&bytes[cursor]) {
                                cursor += 1;
                            }
                            while cursor < bytes.len() && (0x20..=0x2f).contains(&bytes[cursor]) {
                                cursor += 1;
                            }
                            if cursor < bytes.len() && (0x40..=0x7e).contains(&bytes[cursor]) {
                                cursor += 1;
                            }
                            index = cursor;
                        }
                        Some(b']') => {
                            let mut cursor = index + 2;
                            let mut terminated = false;
                            while cursor < bytes.len() {
                                if bytes[cursor] == 0x07 {
                                    cursor += 1;
                                    terminated = true;
                                    break;
                                }
                                if bytes[cursor] == ESC && bytes.get(cursor + 1) == Some(&b'\\') {
                                    cursor += 2;
                                    terminated = true;
                                    break;
                                }
                                cursor += 1;
                            }
                            let _ = terminated;
                            index = cursor;
                        }
                        Some(byte) if (0x40..=0x5a).contains(&byte) || byte == b'\\' || byte == b'_' || byte == b'-' => {
                            index += 2;
                        }
                        _ => {
                            out.push(bytes[index]);
                            index += 1;
                        }
                    }
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            let stripped = String::from_utf8(out).map_err(|_| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(stripped));
            Ok(Value::Object(result))
        }
        "push" => {
            let chunk = field_str(&request, "chunk").ok_or_else(|| "invalidRequest".to_string())?;
            let limit_i = field_i64(&request, "limit").ok_or_else(|| "invalidRequest".to_string())?;
            if limit_i < 0 {
                return Err("invalidRequest".to_string());
            }
            let mut state = state_from(&request)?;
            state.pending.extend_from_slice(chunk.as_bytes());
            let mut emitted = Vec::new();
            scan(&mut state, &mut emitted);
            if over_limit(&state.pending, limit_i) {
                if !state.dropping {
                    let record = state.pending.clone();
                    emit_record(&record, &mut emitted);
                }
                let keep_newline = state.inspect && state.depth > 0 && state.pending.ends_with(b"\n");
                state.pending = if keep_newline { vec![b'\n'] } else { Vec::new() };
                state.cursor = 0;
                if state.undecided.is_some() {
                    state.undecided = None;
                    state.depth = 1;
                    state.in_string = false;
                    state.escaped = false;
                    state.inspect = false;
                }
                state.dropping = true;
            }
            Ok(state_to_value(&state, &emitted))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_stderr_diagnostics_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_stderr_diagnostics_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
