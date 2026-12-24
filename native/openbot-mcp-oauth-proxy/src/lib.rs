use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

fn sha256_hex32(input: &str) -> String {
    let hashed = digest(&SHA256, input.as_bytes());
    let mut out = String::with_capacity(32);
    for byte in hashed.as_ref().iter().take(16) {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn sha256_hex64(input: &str) -> String {
    let hashed = digest(&SHA256, input.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in hashed.as_ref() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn is_js_whitespace(item: char) -> bool {
    matches!(item, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

fn is_word_char(item: char) -> bool {
    item.is_ascii_alphanumeric() || item == '_'
}

fn find_case_insensitive(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() || chars.len() < needle_chars.len() {
        return None;
    }
    let mut index = from;
    while index + needle_chars.len() <= chars.len() {
        if needle_chars
            .iter()
            .enumerate()
            .all(|(offset, expected)| chars[index + offset].to_lowercase().eq(expected.to_lowercase()))
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn has_bearer(chars: &[char]) -> bool {
    let mut from = 0;
    while let Some(position) = find_case_insensitive(chars, from, "bearer") {
        let after = position + 6;
        let boundary_after = after >= chars.len() || !is_word_char(chars[after]);
        let mut before = position;
        while before > 0 && is_js_whitespace(chars[before - 1]) {
            before -= 1;
        }
        let before_ok = before == 0 || chars[before - 1] == ',';
        if boundary_after && before_ok {
            return true;
        }
        from = position + 1;
    }
    false
}

fn has_insufficient_scope_error(chars: &[char]) -> bool {
    let mut from = 0;
    while let Some(position) = find_case_insensitive(chars, from, "error") {
        let boundary_before = position == 0 || !is_word_char(chars[position - 1]);
        let mut index = position + 5;
        while index < chars.len() && is_js_whitespace(chars[index]) {
            index += 1;
        }
        if boundary_before && chars.get(index) == Some(&'=') {
            index += 1;
            while index < chars.len() && is_js_whitespace(chars[index]) {
                index += 1;
            }
            if chars.get(index) == Some(&'"') {
                index += 1;
            }
            let literal = "insufficient_scope";
            let end = index + literal.len();
            if end <= chars.len()
                && chars[index..end].iter().map(|item| item.to_lowercase().next().unwrap_or(*item)).collect::<String>()
                    == literal
                && (end >= chars.len() || !is_word_char(chars[end]))
            {
                return true;
            }
        }
        from = position + 1;
    }
    false
}

fn scope_capture(chars: &[char]) -> Option<String> {
    let mut from = 0;
    while let Some(position) = find_case_insensitive(chars, from, "scope") {
        let boundary_before = position == 0 || is_js_whitespace(chars[position - 1]) || chars[position - 1] == ',';
        if boundary_before {
            let mut index = position + 5;
            while index < chars.len() && is_js_whitespace(chars[index]) {
                index += 1;
            }
            if chars.get(index) == Some(&'=') {
                index += 1;
                while index < chars.len() && is_js_whitespace(chars[index]) {
                    index += 1;
                }
                if chars.get(index) == Some(&'"') {
                    let start = index + 1;
                    let mut end = start;
                    while end < chars.len() && chars[end] != '"' && end - start < 512 {
                        end += 1;
                    }
                    if chars.get(end) == Some(&'"') {
                        return Some(chars[start..end].iter().collect());
                    }
                } else {
                    let start = index;
                    let mut end = start;
                    while end < chars.len() && !is_js_whitespace(chars[end]) && chars[end] != ',' && chars[end] != '"' {
                        end += 1;
                    }
                    let length = end - start;
                    if (1..=512).contains(&length)
                        && (end >= chars.len() || is_js_whitespace(chars[end]) || chars[end] == ',')
                    {
                        return Some(chars[start..end].iter().collect());
                    }
                }
            }
        }
        from = position + 1;
    }
    None
}

fn insufficient_scope(challenge: &str) -> Option<Option<String>> {
    let chars: Vec<char> = challenge.chars().collect();
    if !has_bearer(&chars) || !has_insufficient_scope_error(&chars) {
        return None;
    }
    let captured = scope_capture(&chars);
    let trimmed = captured.map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
    Some(trimmed)
}

fn px_value(result: &mut Map<String, Value>, text: String) {
    result.insert("value".to_string(), Value::String(text));
}

fn px_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn px_base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        let first = bytes[index] as u32;
        let second = if remaining > 1 { bytes[index + 1] as u32 } else { 0 };
        let third = if remaining > 2 { bytes[index + 2] as u32 } else { 0 };
        let triple = (first << 16) | (second << 8) | third;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        if remaining > 1 {
            out.push(ALPHABET[(triple >> 6) as usize & 63] as char);
        }
        if remaining > 2 {
            out.push(ALPHABET[triple as usize & 63] as char);
        }
        index += 3;
    }
    out
}

fn route_bearer_text(secret: &str, route: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let signature = ring::hmac::sign(&key, route.as_bytes());
    px_base64url(signature.as_ref())
}

fn on_route_value(path: &str, route: &str) -> bool {
    path == route || path.starts_with(&format!("{route}/"))
}

fn px_on_route(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let path = px_text(record, "path");
    let route = px_text(record, "route");
    let matched = on_route_value(&path, &route);
    px_value(result, if matched { "true".to_string() } else { "false".to_string() });
}

fn px_route_bearer(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let secret = px_text(record, "secret");
    let route = px_text(record, "route");
    px_value(result, route_bearer_text(&secret, &route));
    Ok(())
}

fn px_bad_name_char(ch: char) -> bool {
    let code = ch as u32;
    (code <= 0x1f)
        || (0x7f..=0x9f).contains(&code)
        || code == 0x2028
        || code == 0x2029
        || code == 0x200e
        || code == 0x200f
        || (0x202a..=0x202e).contains(&code)
        || (0x2066..=0x2069).contains(&code)
}

fn px_sanitize_name(raw: &str) -> String {
    let mut replaced = String::with_capacity(raw.len());
    let mut after_bad = false;
    for ch in raw.chars() {
        let bad = px_bad_name_char(ch);
        if !bad {
            replaced.push(ch);
        } else if !after_bad {
            replaced.push(' ');
        }
        after_bad = bad;
    }
    let trimmed = replaced.trim();
    let sliced: String = trimmed.chars().take(80).collect();
    sliced.trim().to_string()
}

fn px_client_info(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let version = px_text(record, "version");
    let agent_name = record.get("agentName").and_then(Value::as_str).unwrap_or("");
    let name = if agent_name.is_empty() {
        None
    } else {
        let cleaned = px_sanitize_name(agent_name);
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    };
    let mut out = Map::new();
    out.insert("name".to_string(), Value::String("openbot".to_string()));
    out.insert(
        "title".to_string(),
        Value::String(match &name {
            Some(text) => format!("{text} (OpenBot)"),
            None => "OpenBot".to_string(),
        }),
    );
    out.insert("version".to_string(), Value::String(version));
    out.insert("websiteUrl".to_string(), Value::String("https://openbot.run".to_string()));
    px_value(result, Value::Object(out).to_string());
}

fn px_initialize_parsed(record: &Map<String, Value>) -> Option<Map<String, Value>> {
    let body = px_text(record, "body");
    let content_type = px_text(record, "contentType");
    if body.len() > 64 * 1024 || !content_type.to_lowercase().contains("json") || !body.contains("\"initialize\"") {
        return None;
    }
    let parsed: Value = serde_json::from_str(&body).ok()?;
    let record = parsed.as_object()?;
    if record.get("method") == Some(&Value::String("initialize".to_string())) {
        Some(record.clone())
    } else {
        None
    }
}

fn px_initialize_request(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    match px_initialize_parsed(record) {
        Some(parsed) => px_value(result, Value::Object(parsed).to_string()),
        None => px_value(result, "null".to_string()),
    }
}

fn px_with_client_info(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let body = px_text(record, "body");
    let Some(mut parsed) = px_initialize_parsed(record) else {
        px_value(result, body);
        return;
    };
    let Some(params_value) = parsed.get("params").cloned() else {
        px_value(result, body);
        return;
    };
    let Some(mut params) = params_value.as_object().cloned() else {
        px_value(result, body);
        return;
    };
    let mut info_result = Map::new();
    px_client_info(record, &mut info_result);
    let info_text = info_result.get("value").and_then(Value::as_str).unwrap_or("{}").to_string();
    let info_value: Value = serde_json::from_str(&info_text).unwrap_or(Value::Null);
    params.insert("clientInfo".to_string(), info_value);
    parsed.insert("params".to_string(), Value::Object(params));
    px_value(result, Value::Object(parsed).to_string());
}

fn allowed_host_value(host: &str, port: i64) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn px_allowed_host(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let host = px_text(record, "host");
    let port = record.get("port").and_then(Value::as_i64).unwrap_or(0);
    let allowed = allowed_host_value(&host, port);
    px_value(result, if allowed { "true".to_string() } else { "false".to_string() });
}

fn authorized_value(header: &str, bearer: &str) -> bool {
    match header.strip_prefix("Bearer ") {
        Some(candidate) => candidate.as_bytes() == bearer.as_bytes(),
        None => false,
    }
}

fn px_authorized(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let header = px_text(record, "header");
    let bearer = px_text(record, "bearer");
    let ok = authorized_value(&header, &bearer);
    px_value(result, if ok { "true".to_string() } else { "false".to_string() });
}

const PX_FORWARDED: [&str; 7] = [
    "accept",
    "content-type",
    "mcp-session-id",
    "mcp-protocol-version",
    "mcp-method",
    "mcp-name",
    "last-event-id",
];

const FORWARDED_RESPONSE_HEADERS: [&str; 4] = [
    "content-type",
    "cache-control",
    "mcp-session-id",
    "mcp-protocol-version",
];

fn px_upstream_headers(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let mut headers: Vec<(String, String)> = Vec::new();
    let set_header = |headers: &mut Vec<(String, String)>, name: &str, value: &str| {
        let lowered = name.to_lowercase();
        if let Some((_, existing)) = headers.iter_mut().find(|(known, _)| *known == lowered) {
            *existing = value.to_string();
        } else {
            headers.push((lowered, value.to_string()));
        }
    };
    if let Some(Value::Array(items)) = record.get("targetHeaders") {
        for item in items {
            let Some(entry) = item.as_object() else {
                continue;
            };
            let key = px_text(entry, "key");
            let value = px_text(entry, "value");
            if key.trim().to_lowercase() != "authorization" {
                set_header(&mut headers, key.trim(), &value);
            }
        }
    }
    match record.get("requestHeaders") {
        Some(Value::Array(items)) => {
            for item in items {
                let Some(entry) = item.as_object() else {
                    continue;
                };
                let name = px_text(entry, "name");
                let Some(value) = entry.get("value").and_then(Value::as_str) else {
                    continue;
                };
                if PX_FORWARDED.contains(&name.as_str()) || name.starts_with("mcp-param-") {
                    set_header(&mut headers, &name, value);
                }
            }
        }
        Some(Value::Object(items)) => {
            for (name, value) in items {
                let Some(value) = value.as_str() else {
                    continue;
                };
                if PX_FORWARDED.contains(&name.as_str()) || name.starts_with("mcp-param-") {
                    set_header(&mut headers, name, value);
                }
            }
        }
        _ => {}
    }
    let token = px_text(record, "token");
    set_header(&mut headers, "authorization", &format!("Bearer {token}"));
    let pairs: Vec<Value> = headers
        .into_iter()
        .map(|(name, value)| {
            let mut pair = Map::new();
            pair.insert("name".to_string(), Value::String(name));
            pair.insert("value".to_string(), Value::String(value));
            Value::Object(pair)
        })
        .collect();
    px_value(result, Value::Array(pairs).to_string());
}

fn forwarded_response_headers(entries: &[Value]) -> Map<String, Value> {
    let mut out = Map::new();
    for name in FORWARDED_RESPONSE_HEADERS {
        let found = entries.iter().find_map(|entry| {
            let Value::Array(pair) = entry else {
                return None;
            };
            let entry_name = pair.first()?.as_str()?;
            let entry_value = pair.get(1)?.as_str()?;
            entry_name.eq_ignore_ascii_case(name).then_some(entry_value)
        });
        if let Some(value) = found {
            out.insert(name.to_string(), Value::String(value.to_string()));
        }
    }
    out
}

fn px_parse_body(body: &str) -> Value {
    if body.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(body).unwrap_or(Value::Null)
}

fn px_jsonrpc_ids(parsed: &Value) -> Vec<Value> {
    let messages: Vec<Value> = match parsed {
        Value::Array(items) => items.clone(),
        other => vec![other.clone()],
    };
    let mut ids = Vec::new();
    for item in &messages {
        let Some(record) = item.as_object() else {
            continue;
        };
        let method_ok = record.get("method").is_some_and(Value::is_string);
        let id_value = record.get("id");
        let id_ok = matches!(id_value, Some(Value::String(_)) | Some(Value::Number(_)) | Some(Value::Null));
        if method_ok && id_ok {
            ids.push(id_value.cloned().unwrap_or(Value::Null));
        }
    }
    ids
}

fn px_json_rpc_requests(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let body = px_text(record, "body");
    let parsed = px_parse_body(&body);
    let batch = parsed.is_array();
    let ids = px_jsonrpc_ids(&parsed);
    let mut out = Map::new();
    out.insert("batch".to_string(), Value::Bool(batch));
    out.insert("requests".to_string(), Value::Array(ids));
    px_value(result, Value::Object(out).to_string());
}

fn notification_methods(body: &str) -> Option<Vec<String>> {
    let parsed = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str::<Value>(body).ok()?
    };
    let messages: Vec<&Value> = match &parsed {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut methods = Vec::new();
    for item in messages {
        let entry = item.as_object()?;
        let method = entry.get("method").and_then(Value::as_str)?;
        if entry.contains_key("id") || method == "notifications/initialized" {
            return None;
        }
        methods.push(method.to_string());
    }
    if methods.is_empty() {
        None
    } else {
        Some(methods)
    }
}

fn px_notification_methods(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let body = px_text(record, "body");
    match notification_methods(&body) {
        Some(methods) => {
            let values: Vec<Value> = methods.into_iter().map(Value::String).collect();
            px_value(result, Value::Array(values).to_string());
        }
        None => px_value(result, "null".to_string()),
    }
}

fn px_challenge_error(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let header = px_text(record, "header");
    let chars: Vec<char> = header.chars().collect();
    let word_char = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    let mut found: Option<String> = None;
    let mut index = 0usize;
    while index + 5 <= chars.len() {
        let is_error = chars[index..index + 5].iter().collect::<String>() == "error";
        let boundary = index == 0 || !word_char(chars[index - 1]);
        if is_error && boundary {
            let mut cursor = index + 5;
            if cursor < chars.len() && chars[cursor] == '=' {
                cursor += 1;
                if cursor < chars.len() && chars[cursor] == '"' {
                    cursor += 1;
                }
                let start = cursor;
                while cursor < chars.len()
                    && cursor - start < 64
                    && (word_char(chars[cursor]) || chars[cursor] == '.' || chars[cursor] == '-')
                {
                    cursor += 1;
                }
                if cursor > start {
                    found = Some(chars[start..cursor].iter().collect());
                    break;
                }
            }
        }
        index += 1;
    }
    match found {
        Some(text) => px_value(result, text),
        None => px_value(result, "null".to_string()),
    }
}

fn refuse_result(method: &str, body: &str, message: &str) -> (i64, Option<String>) {
    if method != "POST" {
        return (405, None);
    }
    let parsed = px_parse_body(body);
    let batch = parsed.is_array();
    let ids = px_jsonrpc_ids(&parsed);
    if ids.is_empty() {
        return (202, None);
    }
    let errors: Vec<Value> = ids
        .iter()
        .map(|id| {
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": id.clone(),
                "error": { "code": -32001, "message": message },
            })
        })
        .collect();
    let body_text = if batch {
        Value::Array(errors).to_string()
    } else {
        errors[0].to_string()
    };
    (200, Some(body_text))
}

fn px_refuse_plan(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let method = px_text(record, "method");
    let body = px_text(record, "body");
    let message = px_text(record, "message");
    let (status, body_text) = refuse_result(&method, &body, &message);
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from(status));
    out.insert("body".to_string(), body_text.map_or(Value::Null, Value::String));
    px_value(result, Value::Object(out).to_string());
}

fn refusal_error_body(status: i64) -> String {
    let error = if status == 413 { "request_too_large" } else { "forbidden" };
    serde_json::json!({ "error": error }).to_string()
}

fn px_refuse_answer(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let status = record
        .get("status")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut headers = Map::new();
    headers.insert("content-type".to_string(), Value::String("application/json".to_string()));
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from(status));
    out.insert("headers".to_string(), Value::Object(headers));
    out.insert("body".to_string(), Value::String(refusal_error_body(status)));
    px_value(result, Value::Object(out).to_string());
    Ok(())
}

fn px_refuse_reply(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let method = px_text(record, "method");
    let body = px_text(record, "body");
    let message = px_text(record, "message");
    let (status, body_text) = refuse_result(&method, &body, &message);
    let mut headers = Map::new();
    if status == 405 {
        headers.insert("allow".to_string(), Value::String("POST".to_string()));
    } else if status == 200 {
        headers.insert("content-type".to_string(), Value::String("application/json".to_string()));
    }
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from(status));
    out.insert("headers".to_string(), Value::Object(headers));
    out.insert("body".to_string(), body_text.map_or(Value::Null, Value::String));
    px_value(result, Value::Object(out).to_string());
}

fn px_failure_answer(record: &Map<String, Value>, result: &mut Map<String, Value>) {
    let message = px_text(record, "message");
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": null,
        "error": { "code": -32603, "message": message },
    })
    .to_string();
    let mut headers = Map::new();
    headers.insert("content-type".to_string(), Value::String("application/json".to_string()));
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from(502));
    out.insert("headers".to_string(), Value::Object(headers));
    out.insert("body".to_string(), Value::String(body));
    px_value(result, Value::Object(out).to_string());
}

fn px_relay_response(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let status = record
        .get("status")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let method = px_text(record, "method");
    let body = px_text(record, "body");
    let challenge = px_text(record, "challenge");
    if status == 403 && let Some(scope) = insufficient_scope(&challenge) {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("scope".to_string()));
        out.insert("scope".to_string(), scope.map_or(Value::Null, Value::String));
        px_value(result, Value::Object(out).to_string());
        return Ok(());
    }
    if status == 400 && method == "POST" && let Some(methods) = notification_methods(&body) {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("notification".to_string()));
        out.insert(
            "methods".to_string(),
            Value::Array(methods.into_iter().map(Value::String).collect()),
        );
        px_value(result, Value::Object(out).to_string());
        return Ok(());
    }
    let empty = Vec::new();
    let entries = match record.get("headers") {
        Some(Value::Array(items)) => items,
        _ => &empty,
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("forward".to_string()));
    out.insert("status".to_string(), Value::from(status));
    out.insert("headers".to_string(), Value::Object(forwarded_response_headers(entries)));
    out.insert("answered".to_string(), Value::Bool((200..300).contains(&status)));
    px_value(result, Value::Object(out).to_string());
    Ok(())
}

fn px_start_plan(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let port = record
        .get("port")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let saved_present = record.get("savedPresent").and_then(Value::as_bool).unwrap_or(false);
    let saved_port = record.get("savedPort").and_then(Value::as_i64);
    let saved_secret = record.get("savedSecret").and_then(Value::as_str);
    let has_settings = record.get("hasSettings").and_then(Value::as_bool).unwrap_or(false);
    let secret = match (saved_present, saved_secret) {
        (true, Some(saved)) if saved_port.is_none() || saved_port == Some(port) => saved.to_string(),
        _ => {
            let mut bytes = [0u8; 32];
            SystemRandom::new().fill(&mut bytes).map_err(|_| "internal".to_string())?;
            px_base64url(&bytes)
        }
    };
    let write = has_settings
        && (!saved_present || saved_port != Some(port) || saved_secret != Some(secret.as_str()));
    let mut out = Map::new();
    out.insert("secret".to_string(), Value::String(secret));
    out.insert("write".to_string(), Value::Bool(write));
    px_value(result, Value::Object(out).to_string());
    Ok(())
}

fn px_identity(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let port = record
        .get("port")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let secret = px_text(record, "secret");
    px_value(result, sha256_hex64(&format!("{port}\0{secret}")));
    Ok(())
}

fn px_parse_proxy_url(url: &str) -> Option<(String, Option<String>)> {
    let rest = url.strip_prefix("/mcp/")?;
    let bytes = rest.as_bytes();
    let is_hex = |slice: &[u8]| slice.iter().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte));
    if bytes.len() < 32 || !is_hex(&bytes[..32]) {
        return None;
    }
    let route = rest[..32].to_string();
    let mut index = 32usize;
    let mut agent_key = None;
    if bytes.get(index) == Some(&b'/') {
        let start = index + 1;
        if bytes.len() < start + 32 || !is_hex(&bytes[start..start + 32]) {
            return None;
        }
        agent_key = Some(rest[start..start + 32].to_string());
        index = start + 32;
    }
    let tail = &rest[index..];
    if !tail.is_empty() && (!tail.starts_with('?') || tail[1..].contains('#')) {
        return None;
    }
    Some((route, agent_key))
}

fn px_request_refusal(result: &mut Map<String, Value>) {
    let mut headers = Map::new();
    headers.insert("content-type".to_string(), Value::String("application/json".to_string()));
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String("refuse".to_string()));
    out.insert("status".to_string(), Value::from(403));
    out.insert("headers".to_string(), Value::Object(headers));
    out.insert("body".to_string(), Value::String(refusal_error_body(403)));
    px_value(result, Value::Object(out).to_string());
}

fn px_request_plan(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let port = record.get("port").and_then(Value::as_i64);
    let secret = record.get("secret").and_then(Value::as_str);
    let host = px_text(record, "host");
    let url = px_text(record, "url");
    let authorization = px_text(record, "authorization");
    let method = record.get("method").and_then(Value::as_str).unwrap_or("");
    let (Some(port), Some(secret)) = (port, secret) else {
        px_request_refusal(result);
        return Ok(());
    };
    if !allowed_host_value(&host, port) {
        px_request_refusal(result);
        return Ok(());
    }
    let Some((route, agent_key)) = px_parse_proxy_url(&url) else {
        px_request_refusal(result);
        return Ok(());
    };
    let path = match &agent_key {
        Some(key) => format!("{route}/{key}"),
        None => route.clone(),
    };
    let bearer = route_bearer_text(secret, &path);
    if !authorized_value(&authorization, &bearer) {
        px_request_refusal(result);
        return Ok(());
    }
    if method != "POST" && method != "GET" && method != "DELETE" {
        let mut headers = Map::new();
        headers.insert("allow".to_string(), Value::String("POST, GET, DELETE".to_string()));
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String("refuse".to_string()));
        out.insert("status".to_string(), Value::from(405));
        out.insert("headers".to_string(), Value::Object(headers));
        out.insert("body".to_string(), Value::Null);
        px_value(result, Value::Object(out).to_string());
        return Ok(());
    }
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String("relay".to_string()));
    out.insert("method".to_string(), Value::String(method.to_string()));
    out.insert("route".to_string(), Value::String(route));
    out.insert("agentKey".to_string(), agent_key.map_or(Value::Null, Value::String));
    out.insert("path".to_string(), Value::String(path));
    out.insert("readBody".to_string(), Value::Bool(method == "POST"));
    px_value(result, Value::Object(out).to_string());
    Ok(())
}

struct PolicyState {
    failed: Vec<(String, bool)>,
    attempts: HashMap<String, u64>,
}

fn policies() -> &'static Mutex<HashMap<u64, PolicyState>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u64, PolicyState>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_policies() -> Result<std::sync::MutexGuard<'static, HashMap<u64, PolicyState>>, String> {
    policies().lock().map_err(|_| "internal".to_string())
}

fn next_policy_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn policy_instance(record: &Map<String, Value>) -> Result<u64, String> {
    record
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn px_policy_create(result: &mut Map<String, Value>) -> Result<(), String> {
    let instance = next_policy_id();
    lock_policies()?.insert(
        instance,
        PolicyState {
            failed: Vec::new(),
            attempts: HashMap::new(),
        },
    );
    result.insert("instance".to_string(), Value::from(instance));
    Ok(())
}

fn px_policy_route(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let instance = policy_instance(record)?;
    let route = px_text(record, "route");
    let agent_key = record.get("agentKey").and_then(Value::as_str).filter(|key| !key.is_empty());
    let secret = px_text(record, "secret");
    let port = record
        .get("port")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let path = match agent_key {
        Some(key) => format!("{route}/{key}"),
        None => route,
    };
    let bearer = route_bearer_text(&secret, &path);
    let mut guard = lock_policies()?;
    let state = guard.get_mut(&instance).ok_or_else(|| "invalidRequest".to_string())?;
    let mut attempt = state.attempts.get(&path).copied().unwrap_or(0);
    if let Some(position) = state.failed.iter().position(|(known, _)| known == &path) {
        state.failed.remove(position);
        attempt += 1;
        state.attempts.insert(path.clone(), attempt);
    }
    let url = if attempt > 0 {
        format!("http://127.0.0.1:{port}/mcp/{path}?attempt={attempt}")
    } else {
        format!("http://127.0.0.1:{port}/mcp/{path}")
    };
    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(url));
    out.insert("bearer".to_string(), Value::String(bearer));
    px_value(result, Value::Object(out).to_string());
    Ok(())
}

fn px_policy_failed_start(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let instance = policy_instance(record)?;
    let route = px_text(record, "route");
    let guard = lock_policies()?;
    let state = guard.get(&instance).ok_or_else(|| "invalidRequest".to_string())?;
    let found = state
        .failed
        .iter()
        .any(|(path, reported)| !reported && on_route_value(path, &route));
    result.insert("value".to_string(), Value::Bool(found));
    Ok(())
}

fn px_policy_reported_failed_start(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let instance = policy_instance(record)?;
    let route = px_text(record, "route");
    let mut guard = lock_policies()?;
    let state = guard.get_mut(&instance).ok_or_else(|| "invalidRequest".to_string())?;
    for (path, reported) in &mut state.failed {
        if on_route_value(path, &route) {
            *reported = true;
        }
    }
    result.insert("value".to_string(), Value::Bool(true));
    Ok(())
}

fn px_policy_record_start(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let instance = policy_instance(record)?;
    let path = px_text(record, "path");
    let answered = record.get("answered").and_then(Value::as_bool).unwrap_or(false);
    let mut guard = lock_policies()?;
    let state = guard.get_mut(&instance).ok_or_else(|| "invalidRequest".to_string())?;
    if answered {
        if let Some(position) = state.failed.iter().position(|(known, _)| known == &path) {
            state.failed.remove(position);
        }
    } else if let Some((_, reported)) = state.failed.iter_mut().find(|(known, _)| known == &path) {
        *reported = false;
    } else {
        state.failed.push((path, false));
    }
    result.insert("value".to_string(), Value::Bool(true));
    Ok(())
}

fn px_policy_reset(record: &Map<String, Value>, result: &mut Map<String, Value>) -> Result<(), String> {
    let instance = policy_instance(record)?;
    let mut guard = lock_policies()?;
    let state = guard.get_mut(&instance).ok_or_else(|| "invalidRequest".to_string())?;
    state.failed.clear();
    state.attempts.clear();
    result.insert("value".to_string(), Value::Bool(true));
    Ok(())
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "onRoute" => px_on_route(record, &mut result),
        "routeBearer" => px_route_bearer(record, &mut result)?,
        "clientInfo" => px_client_info(record, &mut result),
        "initializeRequest" => px_initialize_request(record, &mut result),
        "withClientInfo" => px_with_client_info(record, &mut result),
        "allowedHost" => px_allowed_host(record, &mut result),
        "authorized" => px_authorized(record, &mut result),
        "upstreamHeaders" => px_upstream_headers(record, &mut result),
        "jsonRpcRequests" => px_json_rpc_requests(record, &mut result),
        "notificationMethods" => px_notification_methods(record, &mut result),
        "challengeError" => px_challenge_error(record, &mut result),
        "refusePlan" => px_refuse_plan(record, &mut result),
        "refuseAnswer" => px_refuse_answer(record, &mut result)?,
        "refuseReply" => px_refuse_reply(record, &mut result),
        "failureAnswer" => px_failure_answer(record, &mut result),
        "relayResponse" => px_relay_response(record, &mut result)?,
        "startPlan" => px_start_plan(record, &mut result)?,
        "identity" => px_identity(record, &mut result)?,
        "requestPlan" => px_request_plan(record, &mut result)?,
        "policyCreate" => px_policy_create(&mut result)?,
        "policyRoute" => px_policy_route(record, &mut result)?,
        "policyFailedStart" => px_policy_failed_start(record, &mut result)?,
        "policyReportedFailedStart" => px_policy_reported_failed_start(record, &mut result)?,
        "policyRecordStart" => px_policy_record_start(record, &mut result)?,
        "policyReset" => px_policy_reset(record, &mut result)?,
        "proxyRoute" => {
            let server_id = record.get("mcpServerId").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let url = record.get("url").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("route".to_string(), Value::String(sha256_hex32(&format!("{server_id}\0{url}"))));
        }
        "proxyAgentKey" => {
            let agent_id = record.get("agentId").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("key".to_string(), Value::String(sha256_hex32(&format!("agent\0{agent_id}"))));
        }
        "insufficientScope" => {
            let challenge = record.get("challenge").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            match insufficient_scope(challenge) {
                None => {
                    result.insert("found".to_string(), Value::Bool(false));
                }
                Some(scope) => {
                    result.insert("found".to_string(), Value::Bool(true));
                    result.insert("scope".to_string(), scope.map_or(Value::Null, Value::String));
                }
            }
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_oauth_proxy_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_oauth_proxy_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
