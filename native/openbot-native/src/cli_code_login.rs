use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn valid_code_segment(text: &str) -> bool {
    let len = utf16_len(text);
    if !(3..=12).contains(&len) {
        return false;
    }
    text.chars().all(|ch| ch.is_ascii_alphanumeric())
}

fn valid_code(text: &str, case_sensitive_upper: bool) -> bool {
    text.split('-').all(|part| {
        if case_sensitive_upper {
            valid_code_segment(part) && part.chars().all(|ch| !ch.is_ascii_lowercase())
        } else {
            valid_code_segment(part)
        }
    })
}

fn strip_terminal_codes(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\u{1b}' && chars.get(index + 1) == Some(&']') {
            index += 2;
            while index < chars.len() && chars[index] != '\u{7}' && chars[index] != '\u{1b}' {
                index += 1;
            }
            index += if chars.get(index) == Some(&'\u{1b}') { 2 } else { 1 };
            out.push(' ');
            continue;
        }
        if ch == '\u{1b}' && chars.get(index + 1) == Some(&'[') {
            index += 2;
            while index < chars.len() && !chars[index].is_ascii_alphabetic() {
                index += 1;
            }
            index += 1;
            continue;
        }
        out.push(if ch == '\r' { '\n' } else { ch });
        index += 1;
    }
    out
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn percent_encode(text: &str, query: bool) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        let encode = byte <= 0x1F
            || byte >= 0x7F
            || matches!(byte, b' ' | b'"' | b'<' | b'>' | b'`' | b'{' | b'}')
            || (query && byte == b'\'');
        if encode {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }
    out
}

struct ParsedUrl {
    href: String,
    https: bool,
    has_search: bool,
    base_href: String,
}

fn parse_url(input: &str) -> Option<ParsedUrl> {
    let cleaned: String = input.chars().filter(|ch| !matches!(ch, '\t' | '\n' | '\r')).collect();
    let trimmed = cleaned.trim_matches(|ch: char| ch <= ' ');
    let colon = trimmed.find(':')?;
    let scheme_raw = &trimmed[..colon];
    let mut scheme_chars = scheme_raw.chars();
    if !scheme_chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
        || !scheme_chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    {
        return None;
    }
    let scheme = scheme_raw.to_lowercase();
    let special = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp" | "file");
    let https = scheme == "https";
    let rest = &trimmed[colon + 1..];
    if !special {
        let (before_fragment, fragment) = match rest.split_once('#') {
            Some((head, tail)) => (head, Some(tail)),
            None => (rest, None),
        };
        let (path, query) = match before_fragment.split_once('?') {
            Some((head, tail)) => (head, Some(tail)),
            None => (before_fragment, None),
        };
        let mut href = format!("{scheme}:{}", percent_encode(path, false));
        if let Some(query) = query.filter(|value| !value.is_empty()) {
            href.push('?');
            href.push_str(&percent_encode(query, false));
        }
        if let Some(fragment) = fragment {
            href.push('#');
            href.push_str(&percent_encode(fragment, false));
        }
        return Some(ParsedUrl { href: href.clone(), https, has_search: query.is_some_and(|value| !value.is_empty()), base_href: href });
    }
    let mut authority_and_path = rest;
    while let Some(stripped) = authority_and_path.strip_prefix(['/', '\\']) {
        authority_and_path = stripped;
    }
    let authority_end = authority_and_path
        .find(['/', '\\', '?', '#'])
        .unwrap_or(authority_and_path.len());
    let authority = &authority_and_path[..authority_end];
    let tail = &authority_and_path[authority_end..];
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((info, host)) => (Some(info), host),
        None => (None, authority),
    };
    let (host_raw, port_raw) = if let Some(end) = hostport.find(']') {
        let (host, after) = hostport.split_at(end + 1);
        (host, after.strip_prefix(':'))
    } else {
        match hostport.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|ch| ch.is_ascii_digit()) => (host, Some(port)),
            _ => (hostport, None),
        }
    };
    if host_raw.is_empty() && scheme != "file" {
        return None;
    }
    if host_raw.bytes().any(|byte| byte <= b' ' || matches!(byte, b'#' | b'<' | b'>' | b'?' | b'@' | b'[' | b']' | b'\\' | b'^' | b'|') && !host_raw.starts_with('[')) {
        return None;
    }
    let host = host_raw.to_lowercase();
    let default_port: Option<u32> = match scheme.as_str() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    };
    let port_text = port_raw.filter(|value| !value.is_empty());
    let port_value: Option<u32> = match port_text {
        Some(text) => {
            let value: u32 = text.parse().ok()?;
            if value > 65535 {
                return None;
            }
            Some(value)
        }
        None => None,
    };
    let (path_raw, query, fragment) = {
        let normalized: String = tail.chars().map(|ch| if ch == '\\' { '/' } else { ch }).collect();
        let (before_fragment, fragment) = match normalized.split_once('#') {
            Some((head, tail)) => (head, Some(tail.to_string())),
            None => (normalized.as_str(), None),
        };
        match before_fragment.split_once('?') {
            Some((head, tail)) => (head.to_string(), Some(tail.to_string()), fragment),
            None => (before_fragment.to_string(), None, fragment),
        }
    };
    let mut segments: Vec<String> = Vec::new();
    let parts: Vec<&str> = path_raw.split('/').collect();
    for (index, segment) in parts.iter().enumerate() {
        let lowered = segment.to_lowercase();
        let is_dot = *segment == "." || lowered == "%2e";
        let is_dotdot = *segment == ".." || lowered == "%2e%2e" || lowered == ".%2e" || lowered == "%2e.";
        if is_dotdot {
            segments.pop();
            if index == parts.len() - 1 {
                segments.push(String::new());
            }
        } else if is_dot {
            if index == parts.len() - 1 {
                segments.push(String::new());
            }
        } else {
            segments.push(percent_encode(segment, false));
        }
    }
    let mut path = segments.join("/");
    if path.is_empty() {
        path = "/".to_string();
    }
    let userinfo_text = userinfo.map(|info| format!("{}@", percent_encode(info, false))).unwrap_or_default();
    let port_text = match port_value.filter(|value| Some(*value) != default_port) {
        Some(value) => format!(":{value}"),
        None => String::new(),
    };
    let query_text = query.as_deref().filter(|value| !value.is_empty());
    let mut href = format!("{scheme}://{userinfo_text}{host}{port_text}{path}");
    let mut base_href = href.clone();
    if let Some(query) = &query {
        href.push('?');
        href.push_str(&percent_encode(query, true));
    }
    if let Some(fragment) = &fragment {
        href.push('#');
        href.push_str(&percent_encode(fragment, false));
        base_href.push('#');
        base_href.push_str(&percent_encode(fragment, false));
    }
    Some(ParsedUrl { has_search: query_text.is_some(), https, href, base_href })
}

fn device_candidates(text: &str) -> Vec<Value> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    lines.pop();
    let mut candidates = Vec::new();
    for line in lines {
        let trimmed = js_trim(line);
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else { continue };
        if value.get("type").and_then(Value::as_str) != Some("verification_url") {
            continue;
        }
        let Some(data) = value.get("data") else { continue };
        let (Some(url), Some(user_code)) = (data.get("verification_url").and_then(Value::as_str), data.get("user_code").and_then(Value::as_str)) else {
            continue;
        };
        let parsed = parse_url(url);
        let (https, base_href, href, has_search) = match &parsed {
            Some(parsed_url) => (parsed_url.https, parsed_url.base_href.clone(), parsed_url.href.clone(), parsed_url.has_search),
            None => (false, String::new(), url.to_string(), false),
        };
        let mut candidate = Map::new();
        candidate.insert("userCode".to_string(), Value::String(user_code.to_string()));
        candidate.insert("userCodeValid".to_string(), Value::Bool(valid_code(user_code, false)));
        candidate.insert("https".to_string(), Value::Bool(https));
        candidate.insert("baseHref".to_string(), Value::String(base_href));
        candidate.insert("href".to_string(), Value::String(href));
        candidate.insert("hasSearch".to_string(), Value::Bool(has_search));
        candidates.push(Value::Object(candidate));
    }
    candidates
}

fn read_prompt(request: &Value) -> Result<Value, String> {
    let flow = field_str(request, "flow").ok_or_else(invalid)?;
    let text = strip_terminal_codes(field_str(request, "text").ok_or_else(invalid)?);
    let lines: Vec<&str> = text.split('\n').map(js_trim).collect();
    let mut device_event = Value::Null;
    if flow == "device" {
        let candidates = device_candidates(&text);
        device_event = run(serde_json::json!({ "op": "devicePromptSelect", "candidates": candidates }))?["prompt"].take();
        if let Some(event) = device_event.as_object_mut() {
            event.insert("flow".to_string(), Value::String(flow.to_string()));
        }
    }
    let confirm_code = run(serde_json::json!({ "op": "codeAfterConfirm", "lines": lines }))?["value"].take();
    let enter_code = run(serde_json::json!({ "op": "codeOnEnterLine", "text": text }))?["value"].take();
    let prompt = run(serde_json::json!({
        "op": "cliCodePrompt",
        "flow": flow,
        "text": text,
        "deviceEvent": device_event,
        "confirmCode": confirm_code,
        "enterCode": enter_code,
    }))?;
    let value = match prompt["value"].as_str() {
        Some(document) => serde_json::from_str(document).map_err(|_| invalid())?,
        None => Value::Null,
    };
    Ok(serde_json::json!({ "value": value }))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "readPrompt" => read_prompt(&request),
        "cliCodePrompt" => {
            let flow = field_str(&request, "flow").unwrap_or("").to_string();
            let text = field_str(&request, "text").unwrap_or("").to_string();
            if flow == "device"
                && let Some(event) = request.get("deviceEvent").filter(|value| !value.is_null()) {
                    let mut out = Map::new();
                    out.insert("value".to_string(), Value::String(event.to_string()));
                    return Ok(Value::Object(out));
                }
            let is_url_char = |ch: char| !(ch.is_whitespace() || ch == '"' || ch == '\'' || ch == '<' || ch == '>');
            let find_token_url = |needle: &str, case_sensitive: bool| -> Option<String> {
                let haystack = if case_sensitive { text.clone() } else { text.to_lowercase() };
                let mut search_from = 0usize;
                while let Some(found) = haystack.get(search_from..).and_then(|slice| slice.find(needle)) {
                    let start = search_from + found;
                    let after = start + needle.len();
                    let token_end = text[after..]
                        .char_indices()
                        .find(|(_, ch)| !is_url_char(*ch))
                        .map(|(offset, _)| after + offset)
                        .unwrap_or(text.len());
                    if token_end < text.len() && token_end > after {
                        return Some(text[start..token_end].to_string());
                    }
                    search_from = after;
                }
                None
            };
            let device_url = if flow == "device" {
                let lower = text.to_ascii_lowercase();
                let mut found_url: Option<String> = None;
                let mut search_from = 0usize;
                while let Some(found) = lower.get(search_from..).and_then(|slice| slice.find("open:")) {
                    let after_open = search_from + found + 5;
                    let mut cursor = after_open;
                    while cursor < text.len() && matches!(text.as_bytes().get(cursor), Some(b' ') | Some(b'\t')) {
                        cursor += 1;
                    }
                    if lower.get(cursor..cursor + 8) == Some("https://") {
                        let token_start = cursor + 8;
                        let token_end = text[token_start..]
                            .char_indices()
                            .find(|(_, ch)| !is_url_char(*ch))
                            .map(|(offset, _)| token_start + offset)
                            .unwrap_or(text.len());
                        if token_end < text.len() && token_end > token_start {
                            found_url = Some(text[cursor..token_end].to_string());
                            break;
                        }
                    }
                    search_from = after_open;
                }
                found_url
            } else {
                None
            };
            let url = device_url
                .or_else(|| find_token_url("https://", true))
                .unwrap_or_default();
            let finish_null = || -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::Null);
                Ok(Value::Object(out))
            };
            if url.is_empty() {
                return finish_null();
            }
            let href_of = |raw: &str| -> Option<String> {
                let rest = raw.strip_prefix("https://").or_else(|| raw.strip_prefix("HTTPS://"))?;
                let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                if host_end == 0 {
                    return None;
                }
                if host_end == rest.len() {
                    Some(format!("{raw}/"))
                } else {
                    Some(raw.to_string())
                }
            };
            let Some(href) = href_of(&url) else {
                return finish_null();
            };
            let rendered: Value = if flow == "paste" {
                let lower = text.to_lowercase();
                let has_paste = lower.contains("paste the authorization code") || lower.contains("paste code");
                if !has_paste {
                    return finish_null();
                }
                serde_json::json!({ "flow": flow, "verificationUrl": href })
            } else if flow == "link" {
                serde_json::json!({ "flow": flow, "verificationUrl": href })
            } else {
                let user_code = request
                    .get("confirmCode")
                    .and_then(Value::as_str)
                    .map(|text| text.to_string())
                    .or_else(|| request.get("enterCode").and_then(Value::as_str).map(|text| text.to_string()));
                let Some(user_code) = user_code else {
                    return finish_null();
                };
                let (before_fragment, fragment) = match url.find('#') {
                    Some(index) => (&url[..index], &url[index..]),
                    None => (url.as_str(), ""),
                };
                let (base_main, query) = match before_fragment.find('?') {
                    Some(index) => (&before_fragment[..index], &before_fragment[index + 1..]),
                    None => (before_fragment, ""),
                };
                let base_raw = format!("{base_main}{fragment}");
                let base_href = href_of(&base_raw).unwrap_or(base_raw);
                serde_json::json!({
                    "flow": flow,
                    "userCode": user_code,
                    "verificationUrl": base_href,
                    "verificationUrlComplete": if query.is_empty() { Value::Null } else { Value::String(href) },
                })
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "pastedCode" => {
            let value = request.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
            let max_length = request.get("maxLength").and_then(Value::as_u64).ok_or_else(invalid)?;
            let trimmed = js_trim(value);
            let has_control = trimmed.chars().any(|ch| (ch as u32) < 0x20 || ch as u32 == 0x7f);
            nullable_result(
                if trimmed.is_empty() || utf16_len(trimmed) as u64 > max_length || has_control {
                    None
                } else {
                    Some(trimmed.to_string())
                },
            )
        }
        "pasteSupported" => {
            let platform = request.get("platform").and_then(Value::as_str).unwrap_or("");
            bool_result(platform == "linux")
        }
        "terminalCommandArgs" => {
            let supported = request.get("supported").and_then(Value::as_bool).unwrap_or(false);
            if !supported {
                let mut result = Map::new();
                result.insert("supported".to_string(), Value::Bool(false));
                return Ok(Value::Object(result));
            }
            let quoted = request
                .get("quotedArgv")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut args_text = vec!["exec \"$OPENBOT_LOGIN_EXECUTABLE\"".to_string()];
            for item in quoted {
                args_text.push(item.as_str().ok_or_else(invalid)?.to_string());
            }
            let line = args_text.join(" ");
            let mut result = Map::new();
            result.insert("supported".to_string(), Value::Bool(true));
            result.insert("file".to_string(), Value::String("script".to_string()));
            result.insert(
                "args".to_string(),
                Value::Array(vec![
                    Value::String("-q".to_string()),
                    Value::String("-e".to_string()),
                    Value::String("-f".to_string()),
                    Value::String("-c".to_string()),
                    Value::String(line),
                    Value::String("/dev/null".to_string()),
                ]),
            );
            Ok(Value::Object(result))
        }
        "codeAfterConfirm" => {
            let lines = request.get("lines").and_then(Value::as_array).ok_or_else(invalid)?;
            let texts: Vec<&str> = lines.iter().filter_map(Value::as_str).collect();
            let confirm = texts.iter().position(|line| {
                let lowered = line.to_lowercase();
                lowered.contains("confirm this code") || lowered.contains("enter this one-time code")
            });
            let found = match confirm {
                None => None,
                Some(index) => {
                    let end = texts.len().saturating_sub(1);
                    texts[index + 1..end]
                        .iter()
                        .find(|line| !line.is_empty())
                        .filter(|code| valid_code(code, true))
                        .map(|code| code.to_string())
                }
            };
            nullable_result(found)
        }
        "codeOnEnterLine" => {
            let text = request.get("text").and_then(Value::as_str).unwrap_or("");
            let lowered = text.to_ascii_lowercase();
            let mut found: Option<String> = None;
            let mut from = 0usize;
            while let Some(at) = lowered[from..].find("enter ") {
                let start = from + at + "enter ".len();
                let rest = &lowered[start..];
                let after_code_word = rest.strip_prefix("this ").unwrap_or(rest);
                if after_code_word.starts_with("code") {
                    let mut cursor = start + (rest.len() - after_code_word.len()) + "code".len();
                    // optional [^:\n]*:
                    let bytes = text.as_bytes();
                    let mut scan = cursor;
                    while scan < bytes.len() && bytes[scan] != b':' && bytes[scan] != b'\n' {
                        scan += 1;
                    }
                    if bytes.get(scan) == Some(&b':') {
                        cursor = scan + 1;
                    }
                    while text[cursor..].starts_with([' ', '\t']) {
                        cursor += 1;
                    }
                    let code_start = cursor;
                    while text[cursor..]
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '-')
                    {
                        cursor += text[cursor..].chars().next().map(char::len_utf8).unwrap_or(0);
                    }
                    let candidate = &text[code_start..cursor];
                    let mut tail = cursor;
                    while text[tail..].starts_with([' ', '\t']) {
                        tail += 1;
                    }
                    if text[tail..].starts_with('\n') && valid_code(candidate, true) {
                        found = Some(candidate.to_string());
                        break;
                    }
                    let _ = &text[..0];
                }
                from = start;
            }
            nullable_result(found)
        }
        "devicePromptCandidates" => {
            let text = field_str(&request, "text").unwrap_or("");
            let mut result = Map::new();
            result.insert("candidates".to_string(), Value::Array(device_candidates(text)));
            Ok(Value::Object(result))
        }
        "devicePromptSelect" => {
            let candidates = request
                .get("candidates")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut found: Option<Map<String, Value>> = None;
            for candidate in candidates {
                let valid_code = candidate
                    .get("userCodeValid")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let https = candidate.get("https").and_then(Value::as_bool).unwrap_or(false);
                if !valid_code || !https {
                    continue;
                }
                let mut prompt = Map::new();
                prompt.insert(
                    "userCode".to_string(),
                    Value::String(
                        candidate
                            .get("userCode")
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ),
                );
                prompt.insert(
                    "verificationUrl".to_string(),
                    Value::String(
                        candidate
                            .get("baseHref")
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ),
                );
                prompt.insert(
                    "verificationUrlComplete".to_string(),
                    if candidate.get("hasSearch").and_then(Value::as_bool) == Some(true) {
                        candidate.get("href").cloned().unwrap_or(Value::Null)
                    } else {
                        Value::Null
                    },
                );
                found = Some(prompt);
                break;
            }
            let mut result = Map::new();
            result.insert(
                "prompt".to_string(),
                found.map_or(Value::Null, Value::Object),
            );
            Ok(Value::Object(result))
        }
        "stripTerminalCodes" => {
            let value = request.get("value").and_then(Value::as_str).unwrap_or("");
            string_result(&strip_terminal_codes(value))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_cli_code_login_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn device_prompt_candidates_handles_utf8_text() {
        let res = run(json!({
            "op": "devicePromptCandidates",
            "text": "Abre https://ejemplo.es/device y escribe ABCD-1234"
        }))
        .unwrap();
        assert!(res["candidates"].is_array());
    }
}
