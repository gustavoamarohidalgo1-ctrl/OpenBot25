use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn pp_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}

fn pp_latin1_bytes(text: &str) -> Vec<u8> {
    text.chars().map(|ch| ch as u8).collect()
}

fn pp_parse_port(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let port: i64 = text.parse().ok()?;
    if (1..=65_535).contains(&port) {
        Some(port)
    } else {
        None
    }
}

fn pp_parse_authority(text: &str, default_port: Option<i64>) -> Option<(String, i64)> {
    let (host, port_text): (String, Option<String>) = if let Some(rest) = text.strip_prefix('[') {
        let close = rest.find(']')?;
        let inside = &rest[..close];
        if inside.is_empty()
            || !inside
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() || ch == '.' || ch == ':')
        {
            return None;
        }
        let after = &rest[close + 1..];
        if after.is_empty() {
            (inside.to_string(), None)
        } else {
            (
                inside.to_string(),
                Some(after.strip_prefix(':')?.to_string()),
            )
        }
    } else {
        match text.find(':') {
            Some(index) => (
                text[..index].to_string(),
                Some(text[index + 1..].to_string()),
            ),
            None => (text.to_string(), None),
        }
    };
    if host.is_empty()
        || host.chars().count() > 255
        || host
            .chars()
            .any(|ch| ch == ':' || ch == '[' || ch == ']' || ch == '/' || ch.is_whitespace())
    {
        return None;
    }
    let port = match &port_text {
        Some(text) => pp_parse_port(text)?,
        None => default_port?,
    };
    Some((host, port))
}

fn pp_parse_int16(word: &str) -> Option<i64> {
    let trimmed = word.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
    let (sign, digits) = if let Some(rest) = trimmed.strip_prefix('-') {
        (-1i64, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (1i64, rest)
    } else {
        (1i64, trimmed)
    };
    let hex: String = digits
        .chars()
        .take_while(|ch| ch.is_ascii_hexdigit())
        .collect();
    if hex.is_empty() {
        return None;
    }
    i64::from_str_radix(&hex, 16).ok().map(|value| sign * value)
}

fn pp_ipv6_words(host: &str) -> Option<Vec<i64>> {
    let mut text = host.split('%').next().unwrap_or("").to_string();
    let mut dotted_start: Option<usize> = None;
    for (start, ch) in text.char_indices() {
        if !ch.is_ascii_digit() {
            continue;
        }
        let suffix = &text[start..];
        let parts: Vec<&str> = suffix.split('.').collect();
        if parts.len() == 4
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            dotted_start = Some(start);
            break;
        }
    }
    if let Some(start) = dotted_start {
        let suffix = text[start..].to_string();
        let nums: Vec<i64> = suffix
            .split('.')
            .filter_map(|part| part.parse().ok())
            .collect();
        if nums.len() == 4 {
            let high_hex = format!("{:x}", (nums[0] << 8) | nums[1]);
            let low_hex = format!("{:x}", (nums[2] << 8) | nums[3]);
            text = format!("{}:{}:{}", &text[..start], high_hex, low_hex);
        }
    }
    let halves: Vec<&str> = text.split("::").collect();
    if halves.len() > 2 {
        return None;
    }
    let parse_side = |side: &str| -> Vec<Option<i64>> {
        if side.is_empty() {
            Vec::new()
        } else {
            side.split(':').map(pp_parse_int16).collect()
        }
    };
    let left = parse_side(halves[0]);
    let words: Vec<Option<i64>> = if halves.len() == 1 {
        if 8usize.checked_sub(left.len()).unwrap_or(usize::MAX) != 0 {
            return None;
        }
        left
    } else {
        let right = parse_side(halves[1]);
        let total = left.len() + right.len();
        if total >= 8 {
            return None;
        }
        let mut words: Vec<Option<i64>> = left;
        for _ in total..8 {
            words.push(Some(0));
        }
        words.extend(right);
        words
    };
    if words.len() != 8 {
        return None;
    }
    let mut out: Vec<i64> = Vec::new();
    for word in words {
        let value = word?;
        if !(0..=0xffff).contains(&value) {
            return None;
        }
        out.push(value);
    }
    Some(out)
}

fn pp_is_ipv4(host: &str) -> Option<[u8; 4]> {
    let mut parts = [0u8; 4];
    let segments: Vec<&str> = host.split('.').collect();
    if segments.len() != 4 {
        return None;
    }
    for (index, segment) in segments.iter().enumerate() {
        if segment.is_empty()
            || segment.len() > 3
            || !segment.bytes().all(|byte| byte.is_ascii_digit())
            || (segment.len() > 1 && segment.starts_with('0'))
        {
            return None;
        }
        let value: u32 = segment.parse().ok()?;
        if value > 255 {
            return None;
        }
        parts[index] = value as u8;
    }
    Some(parts)
}

fn pp_socks_address(host: &str) -> Option<Vec<u8>> {
    if let Some(ipv4) = pp_is_ipv4(host) {
        let mut out = vec![0x01u8];
        out.extend_from_slice(&ipv4);
        return Some(out);
    }
    if let Some(words) = pp_ipv6_words(host) {
        let mut out = vec![0x04u8];
        for word in words {
            out.extend_from_slice(&(word as u16).to_be_bytes());
        }
        return Some(out);
    }
    let name = host.as_bytes();
    if name.is_empty() || name.len() > 255 {
        return None;
    }
    let mut out = vec![0x03u8, name.len() as u8];
    out.extend_from_slice(name);
    Some(out)
}

fn pp_normalize_path(path: &str) -> String {
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut result = format!("/{}", segments.join("/"));
    if trailing && result != "/" {
        result.push('/');
    }
    result
}

fn pp_http_url(target: &str) -> Option<(String, String)> {
    match target.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("http://") => {}
        _ => return None,
    }
    let rest = &target[7..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host_header = match authority.rfind('@') {
        Some(index) => &authority[index + 1..],
        None => authority,
    };
    if host_header.is_empty() {
        return None;
    }
    let tail = &rest[authority_end..];
    let tail = match tail.find('#') {
        Some(index) => &tail[..index],
        None => tail,
    };
    let encode_spaces = |text: &str| -> String { text.replace(' ', "%20") };
    let path_search = if tail.is_empty() {
        "/".to_string()
    } else if let Some(query) = tail.strip_prefix('?') {
        format!("/{}", encode_spaces(&format!("?{query}")))
    } else {
        let (path, search) = match tail.find('?') {
            Some(index) => (&tail[..index], &tail[index..]),
            None => (tail, ""),
        };
        let path = path.replace('\\', "/");
        format!(
            "{}{}",
            encode_spaces(&pp_normalize_path(&path)),
            encode_spaces(search)
        )
    };
    Some((host_header.to_string(), path_search))
}

fn pp_parse_request(head: &str, expected: &[u8], hop_headers: &[String]) -> String {
    let null_result = || "{\"kind\":\"null\"}".to_string();
    let lines: Vec<&str> = head.split("\r\n").collect();
    let first = lines.first().copied().unwrap_or("");
    let parts: Vec<&str> = first.split(' ').collect();
    if parts.len() > 3 || parts.len() < 3 {
        return null_result();
    }
    let method = parts[0];
    let target = parts[1];
    let version = parts[2];
    if version != "HTTP/1.0" && version != "HTTP/1.1" {
        return null_result();
    }
    let mut headers: Vec<String> = Vec::new();
    let mut authorized = false;
    for line in lines.iter().skip(1) {
        let Some(colon) = line.find(':') else {
            return null_result();
        };
        if colon == 0 {
            return null_result();
        }
        let name = pp_trim(&line[..colon]).to_lowercase();
        if name == "proxy-authorization" {
            authorized = pp_latin1_bytes(pp_trim(&line[colon + 1..])) == expected;
        }
        if !hop_headers.iter().any(|known| known == &name) {
            headers.push(line.to_string());
        }
    }
    if !authorized {
        return "{\"kind\":\"signIn\"}".to_string();
    }
    if method == "CONNECT" {
        return match pp_parse_authority(target, None) {
            Some((host, port)) => serde_json::json!({
                "kind": "connect",
                "host": host,
                "port": port,
            })
            .to_string(),
            None => null_result(),
        };
    }
    let Some((host_header, path_search)) = pp_http_url(target) else {
        return null_result();
    };
    let Some((host, port)) = pp_parse_authority(&host_header, Some(80)) else {
        return null_result();
    };
    let mut request_lines: Vec<String> = vec![format!("{method} {path_search} {version}")];
    request_lines.extend(headers);
    request_lines.push("Connection: close".to_string());
    request_lines.push(String::new());
    request_lines.push(String::new());
    serde_json::json!({
        "kind": "http",
        "host": host,
        "port": port,
        "head": request_lines.join("\r\n"),
    })
    .to_string()
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bp_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn bp_parse_port(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let port: i64 = text.parse().ok()?;
    if (1..=65_535).contains(&port) {
        Some(port)
    } else {
        None
    }
}

fn bp_op_parse_port(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).unwrap_or("");
    match bp_parse_port(text) {
        Some(port) => bp_value_result(Value::from(port)),
        None => bp_value_result(Value::Null),
    }
}

fn bp_op_parse_authority(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let default_port = record.get("defaultPort").and_then(Value::as_i64);
    let parse_tail = |host: &str, rest: &str| -> Option<(String, i64)> {
        let port = if rest.is_empty() {
            default_port?
        } else {
            bp_parse_port(rest.strip_prefix(':')?)?
        };
        if host.is_empty()
            || host
                .chars()
                .map(|character| character.len_utf16())
                .sum::<usize>()
                > 255
        {
            return None;
        }
        Some((host.to_string(), port))
    };
    let parsed = if let Some(inner) = text.strip_prefix('[') {
        let Some(close) = inner.find(']') else {
            return bp_value_result(Value::Null);
        };
        let host = &inner[..close];
        if host.is_empty()
            || !host.chars().all(|character| {
                character.is_ascii_hexdigit() || character == ':' || character == '.'
            })
        {
            return bp_value_result(Value::Null);
        }
        parse_tail(host, &inner[close + 1..])
    } else {
        let (host, rest) = match text.find(':') {
            Some(at) => (&text[..at], &text[at..]),
            None => (text, ""),
        };
        if host.is_empty()
            || host.chars().any(|character| {
                character == ':'
                    || character == '['
                    || character == ']'
                    || character == '/'
                    || character.is_whitespace()
            })
        {
            return bp_value_result(Value::Null);
        }
        parse_tail(host, rest)
    };
    match parsed {
        Some((host, port)) => {
            let mut out = Map::new();
            out.insert("host".to_string(), Value::String(host));
            out.insert("port".to_string(), Value::from(port));
            bp_value_result(Value::Object(out))
        }
        None => bp_value_result(Value::Null),
    }
}

fn bp_ipv6_words(host: &str) -> Option<Vec<i64>> {
    let mut text = host.split('%').next().unwrap_or("").to_string();
    let mut tail: Option<(usize, [String; 4])> = None;
    for (start, ch) in text.char_indices() {
        if !ch.is_ascii_digit() {
            continue;
        }
        let suffix = &text[start..];
        let parts: Vec<&str> = suffix.split('.').collect();
        if parts.len() == 4
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            tail = Some((
                start,
                [
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[2].to_string(),
                    parts[3].to_string(),
                ],
            ));
            break;
        }
    }
    if let Some((start, [a, b, c, d])) = tail {
        let word = |high: &str, low: &str| -> String {
            let high_num: f64 = high.parse().unwrap_or(0.0);
            let low_num: f64 = low.parse().unwrap_or(0.0);
            let combined = ((high_num as i64 as i32) << 8) | (low_num as i64 as i32);
            format!("{:x}", combined)
        };
        text = format!("{}{}:{}", &text[..start], word(&a, &b), word(&c, &d));
    }
    let halves: Vec<&str> = text.split("::").collect();
    if halves.len() > 2 {
        return None;
    }
    let parse_part = |part: Option<&&str>| -> Vec<f64> {
        match part {
            Some(value) if !value.is_empty() => value
                .split(':')
                .map(|word| {
                    let trimmed = word.trim_start();
                    i64::from_str_radix(trimmed, 16)
                        .map(|number| number as f64)
                        .unwrap_or(f64::NAN)
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let left = parse_part(halves.first());
    let right = parse_part(halves.get(1));
    let missing = 8i64 - left.len() as i64 - right.len() as i64;
    if halves.len() == 1 {
        if missing != 0 {
            return None;
        }
    } else if missing < 1 {
        return None;
    }
    let mut words: Vec<f64> = Vec::new();
    words.extend(left.iter().copied());
    if halves.len() > 1 {
        words.resize(8 - right.len(), 0.0);
    }
    words.extend(right.iter().copied());
    if words
        .iter()
        .all(|word| word.fract() == 0.0 && *word >= 0.0 && *word <= 65535.0)
    {
        Some(words.into_iter().map(|word| word as i64).collect())
    } else {
        None
    }
}

fn bp_op_ipv6_words(request: &Value) -> Result<Value, String> {
    let host = request.get("host").and_then(Value::as_str).unwrap_or("");
    match bp_ipv6_words(host) {
        Some(words) => bp_value_result(Value::Array(words.into_iter().map(Value::from).collect())),
        None => bp_value_result(Value::Null),
    }
}

fn bp_op_address_refused_response(request: &Value) -> Result<Value, String> {
    let body = request.get("body").and_then(Value::as_str).unwrap_or("");
    let text = format!(
        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "parsePort" => bp_op_parse_port(&request),
        "parseAuthority" => bp_op_parse_authority(&request),
        "ipv6Words" => bp_op_ipv6_words(&request),
        "addressRefusedResponse" => bp_op_address_refused_response(&request),
        "parseRequest" => {
            let head = field_str(&request, "head")
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string();
            let expected_text = field_str(&request, "expectedAuthorization")
                .unwrap_or("")
                .to_string();
            let hop_headers: Vec<String> = request
                .get("hopHeaders")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(|text| text.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            string_result(pp_parse_request(
                &head,
                &pp_latin1_bytes(&expected_text),
                &hop_headers,
            ))
        }
        "socksAddress" => {
            let host = field_str(&request, "host")
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string();
            let bytes = pp_socks_address(&host).map(|list| {
                list.iter()
                    .map(|byte| Value::from(*byte))
                    .collect::<Vec<Value>>()
            });
            string_result(serde_json::json!({ "bytes": bytes }).to_string())
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_proxy_parse_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_browser_proxy_parse_next(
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
            .map_err(|_| "invalidRequest".to_string())?;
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
