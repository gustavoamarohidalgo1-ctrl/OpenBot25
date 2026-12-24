use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const ESC: u8 = 0x1b;

#[derive(Clone)]
struct Undecided {
    open: usize,
    at: usize,
    newline: bool,
    indented: bool,
}

struct StreamState {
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

fn try_escape(bytes: &[u8], at: usize) -> Option<usize> {
    if at + 1 >= bytes.len() {
        return None;
    }
    let next = bytes[at + 1];
    if next == b'[' {
        let mut index = at + 2;
        while index < bytes.len() && (0x30..=0x3f).contains(&bytes[index]) {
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
    if (0x40..=0x5a).contains(&next) || next == b'\\' || (0x5d..=0x5f).contains(&next) {
        return Some(at + 2);
    }
    None
}

fn strip_ansi(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == ESC
            && let Some(end) = try_escape(bytes, index)
        {
            index = end;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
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

fn emit_record(record: &[u8], emitted: &mut Vec<String>) {
    let stripped = strip_ansi(record);
    let text = String::from_utf8_lossy(&stripped);
    emitted.push(js_trim(&text).to_string());
}

fn reset_scan(state: &mut StreamState) {
    state.cursor = 0;
    state.depth = 0;
    state.in_string = false;
    state.escaped = false;
    state.inspect = false;
    state.undecided = None;
}

fn take_record(state: &mut StreamState, end: usize, emitted: &mut Vec<String>) {
    if !state.dropping {
        emit_record(&state.pending[..end], emitted);
    }
    state.dropping = false;
    state.pending.drain(..=end);
    reset_scan(state);
}

fn decide_undecided(state: &mut StreamState) -> bool {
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

fn scan(state: &mut StreamState, emitted: &mut Vec<String>) {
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

fn over_limit(pending: &[u8], limit: i64) -> bool {
    pending.len() as i64 > limit
        && String::from_utf8_lossy(pending).encode_utf16().count() as i64 > limit
}

fn parse_state(value: &Value) -> Option<StreamState> {
    let pending = value.get("pending")?.as_str()?;
    let cursor = value.get("cursor")?.as_i64()?;
    let depth = value.get("depth")?.as_i64()?;
    if cursor < 0 || depth < 0 || cursor as usize > pending.len() {
        return None;
    }
    let quote_bytes = value.get("quote")?.as_str()?.as_bytes();
    if quote_bytes.len() != 1 {
        return None;
    }
    let undecided = match value.get("undecided") {
        Some(Value::Null) | None => None,
        Some(raw) => {
            let open = raw.get("open")?.as_i64()?;
            let at = raw.get("at")?.as_i64()?;
            if open < 0 || at < 0 {
                return None;
            }
            Some(Undecided {
                open: open as usize,
                at: at as usize,
                newline: raw.get("newline")?.as_bool()?,
                indented: raw.get("indented")?.as_bool()?,
            })
        }
    };
    Some(StreamState {
        pending: pending.as_bytes().to_vec(),
        cursor: cursor as usize,
        depth,
        in_string: value.get("inString")?.as_bool()?,
        escaped: value.get("escaped")?.as_bool()?,
        inspect: value.get("inspect")?.as_bool()?,
        quote: quote_bytes[0],
        undecided,
        dropping: value.get("dropping")?.as_bool()?,
    })
}

fn serialize_state(state: &StreamState, emitted: &[String]) -> Value {
    let mut out = Map::new();
    out.insert(
        "pending".to_string(),
        Value::String(String::from_utf8_lossy(&state.pending).into_owned()),
    );
    out.insert("cursor".to_string(), Value::Number(state.cursor.into()));
    out.insert("depth".to_string(), Value::Number(state.depth.into()));
    out.insert("inString".to_string(), Value::Bool(state.in_string));
    out.insert("escaped".to_string(), Value::Bool(state.escaped));
    out.insert("inspect".to_string(), Value::Bool(state.inspect));
    out.insert(
        "quote".to_string(),
        Value::String((state.quote as char).to_string()),
    );
    out.insert(
        "undecided".to_string(),
        match &state.undecided {
            None => Value::Null,
            Some(held) => json!({
                "open": held.open,
                "at": held.at,
                "newline": held.newline,
                "indented": held.indented,
            }),
        },
    );
    out.insert("dropping".to_string(), Value::Bool(state.dropping));
    out.insert("emitted".to_string(), json!(emitted));
    Value::Object(out)
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "shortenDiagnostic" => {
            let text = request.get("text")?.as_str()?;
            let limit = request.get("limit")?.as_u64()? as usize;
            Some(json!({ "value": cut_utf16(text, limit) }))
        }
        "stripAnsi" => {
            let text = request.get("text")?.as_str()?;
            let stripped = strip_ansi(text.as_bytes());
            let decoded = String::from_utf8(stripped).ok()?;
            Some(json!({ "value": decoded }))
        }
        "push" => {
            let chunk = request.get("chunk")?.as_str()?;
            let limit = request.get("limit")?.as_i64()?;
            if limit < 0 {
                return None;
            }
            let mut state = parse_state(request)?;
            state.pending.extend_from_slice(chunk.as_bytes());
            let mut emitted = Vec::new();
            scan(&mut state, &mut emitted);
            if over_limit(&state.pending, limit) {
                if !state.dropping {
                    let record = state.pending.clone();
                    emit_record(&record, &mut emitted);
                }
                let keep_newline =
                    state.inspect && state.depth > 0 && state.pending.ends_with(b"\n");
                state.pending = if keep_newline {
                    vec![b'\n']
                } else {
                    Vec::new()
                };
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
            Some(serialize_state(&state, &emitted))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_stderr_diagnostics_v1(
    input: *const c_char,
) -> *mut c_char {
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

    fn empty_push(chunk: &str, limit: i64) -> Value {
        json!({
            "op": "push",
            "pending": "",
            "cursor": 0,
            "depth": 0,
            "inString": false,
            "escaped": false,
            "inspect": false,
            "quote": "\"",
            "undecided": null,
            "dropping": false,
            "chunk": chunk,
            "limit": limit,
        })
    }

    #[test]
    fn strips_csi_and_osc_ansi_sequences() {
        let res = handle(&json!({
            "op": "stripAnsi",
            "text": "\u{001b}[31merror\u{001b}[0m \u{001b}]8;;https://x\u{0007}link\u{001b}]8;;\u{0007}",
        }))
        .expect("stripAnsi");
        assert_eq!(res["value"], "error link");
    }

    #[test]
    fn pushes_multiline_json_and_utf8_records() {
        let res = handle(&empty_push(
            "ERROR {\"msg\":\"café\",\n\"ok\":true}\nplain línea\n",
            65536,
        ))
        .expect("push");
        let emitted = res["emitted"].as_array().expect("emitted");
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0], "ERROR {\"msg\":\"café\",\n\"ok\":true}");
        assert_eq!(emitted[1], "plain línea");
    }

    #[test]
    fn drops_oversized_unterminated_record() {
        let res = handle(&empty_push("ERROR {\"secret\":\"abcdef1234567890", 16)).expect("push");
        assert_eq!(res["dropping"], true);
        assert_eq!(res["emitted"].as_array().unwrap().len(), 1);
    }
}
