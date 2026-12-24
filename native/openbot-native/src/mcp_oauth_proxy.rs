use ring::digest::{SHA256, digest};
use ring::hmac;
use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

const PX_FORWARDED: [&str; 7] = [
    "accept",
    "content-type",
    "mcp-session-id",
    "mcp-protocol-version",
    "mcp-method",
    "mcp-name",
    "last-event-id",
];

fn sha256_hex32(input: &str) -> String {
    let hashed = digest(&SHA256, input.as_bytes());
    let mut out = String::with_capacity(32);
    for byte in hashed.as_ref().iter().take(16) {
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
                && chars[index..end]
                    .iter()
                    .map(|item| item.to_lowercase().next().unwrap_or(*item))
                    .collect::<String>()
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
                    while end < chars.len()
                        && !is_js_whitespace(chars[end])
                        && chars[end] != ','
                        && chars[end] != '"'
                    {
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
    let trimmed = captured
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    Some(trimmed)
}

fn text_field<'a>(record: &'a Map<String, Value>, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

fn base64url(bytes: &[u8]) -> String {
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

fn bad_name_char(ch: char) -> bool {
    let code = ch as u32;
    code <= 0x1f
        || (0x7f..=0x9f).contains(&code)
        || code == 0x2028
        || code == 0x2029
        || code == 0x200e
        || code == 0x200f
        || (0x202a..=0x202e).contains(&code)
        || (0x2066..=0x2069).contains(&code)
}

fn sanitize_name(raw: &str) -> String {
    let mut replaced = String::with_capacity(raw.len());
    let mut after_bad = false;
    for ch in raw.chars() {
        let bad = bad_name_char(ch);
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

fn build_client_info(record: &Map<String, Value>) -> Value {
    let version = text_field(record, "version");
    let agent_name = text_field(record, "agentName");
    let title = if agent_name.is_empty() {
        "OpenBot".to_string()
    } else {
        let cleaned = sanitize_name(agent_name);
        if cleaned.is_empty() {
            "OpenBot".to_string()
        } else {
            format!("{cleaned} (OpenBot)")
        }
    };
    let mut out = Map::new();
    out.insert("name".to_string(), Value::String("openbot".to_string()));
    out.insert("title".to_string(), Value::String(title));
    out.insert("version".to_string(), Value::String(version.to_string()));
    out.insert("websiteUrl".to_string(), Value::String("https://openbot.run".to_string()));
    Value::Object(out)
}

fn initialize_parsed(record: &Map<String, Value>) -> Option<Map<String, Value>> {
    let body = text_field(record, "body");
    let content_type = text_field(record, "contentType");
    if body.len() > 64 * 1024
        || !content_type.to_lowercase().contains("json")
        || !body.contains("\"initialize\"")
    {
        return None;
    }
    let parsed: Value = serde_json::from_str(body).ok()?;
    let object = parsed.as_object()?;
    if object.get("method") == Some(&Value::String("initialize".to_string())) {
        Some(object.clone())
    } else {
        None
    }
}

fn with_client_info(record: &Map<String, Value>) -> String {
    let body = text_field(record, "body");
    let Some(mut parsed) = initialize_parsed(record) else {
        return body.to_string();
    };
    let Some(mut params) = parsed.get("params").and_then(Value::as_object).cloned() else {
        return body.to_string();
    };
    params.insert("clientInfo".to_string(), build_client_info(record));
    parsed.insert("params".to_string(), Value::Object(params));
    Value::Object(parsed).to_string()
}

fn upstream_headers(record: &Map<String, Value>) -> Vec<Value> {
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut set_header = |name: &str, value: &str| {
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
            let key = text_field(entry, "key");
            let value = text_field(entry, "value");
            if key.trim().to_lowercase() != "authorization" {
                set_header(key.trim(), value);
            }
        }
    }
    if let Some(Value::Array(items)) = record.get("requestHeaders") {
        for item in items {
            let Some(entry) = item.as_object() else {
                continue;
            };
            let name = text_field(entry, "name");
            let Some(value) = entry.get("value").and_then(Value::as_str) else {
                continue;
            };
            if PX_FORWARDED.contains(&name) || name.starts_with("mcp-param-") {
                set_header(name, value);
            }
        }
    }
    let token = text_field(record, "token");
    set_header("authorization", &format!("Bearer {token}"));
    headers
        .into_iter()
        .map(|(name, value)| {
            let mut pair = Map::new();
            pair.insert("name".to_string(), Value::String(name));
            pair.insert("value".to_string(), Value::String(value));
            Value::Object(pair)
        })
        .collect()
}

fn parse_body(body: &str) -> Value {
    if body.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(body).unwrap_or(Value::Null)
}

fn jsonrpc_ids(parsed: &Value) -> Vec<Value> {
    let messages: Vec<&Value> = match parsed {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut ids = Vec::new();
    for item in messages {
        let Some(record) = item.as_object() else {
            continue;
        };
        let method_ok = record.get("method").is_some_and(Value::is_string);
        let id_value = record.get("id");
        let id_ok = matches!(
            id_value,
            Some(Value::String(_) | Value::Number(_) | Value::Null)
        );
        if method_ok && id_ok {
            ids.push(id_value.cloned().unwrap_or(Value::Null));
        }
    }
    ids
}

fn notification_methods(body: &str) -> Option<Vec<Value>> {
    let parsed = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str::<Value>(body).ok()?
    };
    let messages: Vec<&Value> = match &parsed {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut methods: Vec<Value> = Vec::new();
    for item in messages {
        let entry = item.as_object()?;
        let method = entry.get("method").and_then(Value::as_str)?;
        if entry.contains_key("id") || method == "notifications/initialized" {
            return None;
        }
        methods.push(Value::String(method.to_string()));
    }
    if methods.is_empty() {
        None
    } else {
        Some(methods)
    }
}

fn challenge_error(header: &str) -> Option<String> {
    let chars: Vec<char> = header.chars().collect();
    let mut index = 0usize;
    while index + 5 <= chars.len() {
        let is_error = chars[index..index + 5].iter().collect::<String>() == "error";
        let boundary = index == 0 || !is_word_char(chars[index - 1]);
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
                    && (is_word_char(chars[cursor]) || chars[cursor] == '.' || chars[cursor] == '-')
                {
                    cursor += 1;
                }
                if cursor > start {
                    return Some(chars[start..cursor].iter().collect());
                }
            }
        }
        index += 1;
    }
    None
}

fn refuse_plan(record: &Map<String, Value>) -> Map<String, Value> {
    let method = text_field(record, "method");
    let message = text_field(record, "message");
    let mut out = Map::new();
    if method != "POST" {
        out.insert("status".to_string(), Value::from(405));
        out.insert("body".to_string(), Value::Null);
        return out;
    }
    let body = text_field(record, "body");
    let parsed = parse_body(body);
    let batch = parsed.is_array();
    let ids = jsonrpc_ids(&parsed);
    if ids.is_empty() {
        out.insert("status".to_string(), Value::from(202));
        out.insert("body".to_string(), Value::Null);
        return out;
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
    out.insert("status".to_string(), Value::from(200));
    out.insert("body".to_string(), Value::String(body_text));
    out
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op").and_then(Value::as_str)?;
    let mut result = Map::new();
    match op {
        "onRoute" => {
            let path = text_field(record, "path");
            let route = text_field(record, "route");
            let matched = path == route || path.starts_with(&format!("{route}/"));
            result.insert("matched".to_string(), Value::Bool(matched));
        }
        "routeBearer" => {
            let secret = text_field(record, "secret");
            let route = text_field(record, "route");
            let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
            let signature = hmac::sign(&key, route.as_bytes());
            result.insert("bearer".to_string(), Value::String(base64url(signature.as_ref())));
        }
        "proxyRoute" => {
            let server_id = record.get("mcpServerId").and_then(Value::as_str)?;
            let url = record.get("url").and_then(Value::as_str)?;
            result.insert(
                "route".to_string(),
                Value::String(sha256_hex32(&format!("{server_id}\0{url}"))),
            );
        }
        "proxyAgentKey" => {
            let agent_id = record.get("agentId").and_then(Value::as_str)?;
            result.insert(
                "key".to_string(),
                Value::String(sha256_hex32(&format!("agent\0{agent_id}"))),
            );
        }
        "clientInfo" => {
            result.insert("clientInfo".to_string(), build_client_info(record));
        }
        "initializeRequest" => match initialize_parsed(record) {
            Some(parsed) => {
                result.insert("found".to_string(), Value::Bool(true));
                result.insert("request".to_string(), Value::Object(parsed));
            }
            None => {
                result.insert("found".to_string(), Value::Bool(false));
            }
        },
        "withClientInfo" => {
            result.insert("body".to_string(), Value::String(with_client_info(record)));
        }
        "allowedHost" => {
            let host = text_field(record, "host");
            let port = record.get("port").and_then(Value::as_i64).unwrap_or(0);
            let allowed = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
            result.insert("allowed".to_string(), Value::Bool(allowed));
        }
        "authorized" => {
            let header = text_field(record, "header");
            let bearer = text_field(record, "bearer");
            let ok = header
                .strip_prefix("Bearer ")
                .is_some_and(|candidate| candidate.as_bytes() == bearer.as_bytes());
            result.insert("authorized".to_string(), Value::Bool(ok));
        }
        "upstreamHeaders" => {
            result.insert("headers".to_string(), Value::Array(upstream_headers(record)));
        }
        "jsonRpcRequests" => {
            let body = text_field(record, "body");
            let parsed = parse_body(body);
            result.insert("batch".to_string(), Value::Bool(parsed.is_array()));
            result.insert("requests".to_string(), Value::Array(jsonrpc_ids(&parsed)));
        }
        "notificationMethods" => match notification_methods(text_field(record, "body")) {
            Some(methods) => {
                result.insert("found".to_string(), Value::Bool(true));
                result.insert("methods".to_string(), Value::Array(methods));
            }
            None => {
                result.insert("found".to_string(), Value::Bool(false));
            }
        },
        "challengeError" => {
            let error = challenge_error(text_field(record, "header"));
            result.insert("error".to_string(), error.map_or(Value::Null, Value::String));
        }
        "insufficientScope" => {
            let challenge = record.get("challenge").and_then(Value::as_str)?;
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
        "refusePlan" => {
            return Some(Value::Object(refuse_plan(record)));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_oauth_proxy_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_and_agent_key_hash_to_32_hex() {
        let route_resp = dispatch(&serde_json::json!({
            "op": "proxyRoute",
            "mcpServerId": "srv-1",
            "url": "https://mcp.example.com/v1"
        }))
        .unwrap();
        let route = route_resp["route"].as_str().unwrap();
        assert_eq!(route.len(), 32);
        assert!(route.chars().all(|c| c.is_ascii_hexdigit()));

        let key_resp = dispatch(&serde_json::json!({
            "op": "proxyAgentKey",
            "agentId": "ag-ñ-1"
        }))
        .unwrap();
        let key = key_resp["key"].as_str().unwrap();
        assert_eq!(key.len(), 32);
    }

    #[test]
    fn insufficient_scope_handles_utf8_and_non_matching() {
        let matched = dispatch(&serde_json::json!({
            "op": "insufficientScope",
            "challenge": "Bearer realm=\"café\", error=\"insufficient_scope\", scope=\"read:ñ write\""
        }))
        .unwrap();
        assert_eq!(matched["found"], true);
        assert_eq!(matched["scope"], "read:ñ write");

        let miss = dispatch(&serde_json::json!({
            "op": "insufficientScope",
            "challenge": "Bearer error=\"invalid_token\""
        }))
        .unwrap();
        assert_eq!(miss["found"], false);
    }

    #[test]
    fn upstream_headers_and_refuse_plan_work() {
        let headers = dispatch(&serde_json::json!({
            "op": "upstreamHeaders",
            "targetHeaders": [
                { "key": "Authorization", "value": "Bearer ignored" },
                { "key": "X-Custom", "value": "ok" }
            ],
            "requestHeaders": [
                { "name": "accept", "value": "application/json" },
                { "name": "mcp-param-org", "value": "acme" },
                { "name": "cookie", "value": "secret" }
            ],
            "token": "tok-123"
        }))
        .unwrap();
        let arr = headers["headers"].as_array().unwrap();
        assert_eq!(arr.len(), 4);
        assert_eq!(arr[3]["name"], "authorization");
        assert_eq!(arr[3]["value"], "Bearer tok-123");

        let plan = dispatch(&serde_json::json!({
            "op": "refusePlan",
            "method": "POST",
            "body": "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/list\"}",
            "message": "Sign in"
        }))
        .unwrap();
        assert_eq!(plan["status"], 200);
        let parsed: Value = serde_json::from_str(plan["body"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["id"], 7);
        assert_eq!(parsed["error"]["code"], -32001);
    }

    #[test]
    fn with_client_info_and_notifications() {
        let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\"}}";
        let resp = dispatch(&serde_json::json!({
            "op": "withClientInfo",
            "body": body,
            "contentType": "application/json",
            "agentName": "Asistente\u{202e}Ñ",
            "version": "1.2.3"
        }))
        .unwrap();
        let parsed: Value = serde_json::from_str(resp["body"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["params"]["clientInfo"]["title"], "Asistente Ñ (OpenBot)");

        let notifs = dispatch(&serde_json::json!({
            "op": "notificationMethods",
            "body": "[{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}]"
        }))
        .unwrap();
        assert_eq!(notifs["found"], true);
        assert_eq!(notifs["methods"], serde_json::json!(["notifications/progress"]));
    }
}
