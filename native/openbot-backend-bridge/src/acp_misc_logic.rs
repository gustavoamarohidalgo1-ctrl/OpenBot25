use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(record: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    record.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn optional_text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn js_num_eq(value: Option<&Value>, expected: f64) -> bool {
    value.and_then(Value::as_f64) == Some(expected)
}

fn server_text(error: &Value) -> Option<String> {
    let record = error.as_object()?;
    let details = record
        .get("data")
        .and_then(Value::as_object)
        .and_then(|data| data.get("details"))
        .and_then(Value::as_str);
    if let Some(details) = details {
        return Some(details.to_string());
    }
    record
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn json_line(value: &Value) -> String {
    let mut line = serde_json::to_string(value).unwrap_or_default();
    line.push('\n');
    line
}

fn frame(fields: Map<String, Value>) -> String {
    let mut out = Map::new();
    out.insert("jsonrpc".to_string(), Value::String("2.0".to_string()));
    for (key, value) in fields {
        out.insert(key, value);
    }
    json_line(&Value::Object(out))
}

fn text_value(text: &str) -> Value {
    Value::String(text.to_string())
}

fn null_or_text(value: Option<&str>) -> Value {
    value.map_or(Value::Null, text_value)
}

fn action(kind: u64, fields: Vec<(&str, Value)>) -> Value {
    let mut out = Map::new();
    out.insert("k".to_string(), Value::from(kind));
    for (key, value) in fields {
        out.insert(key.to_string(), value);
    }
    Value::Object(out)
}

fn frames_value(frames: Vec<String>) -> Value {
    Value::Array(frames.into_iter().map(Value::String).collect())
}

fn auth_start_frame(method_id: &str, has_on_sign_in_url: bool) -> String {
    let mut params = Map::new();
    params.insert("methodId".to_string(), text_value(method_id));
    if has_on_sign_in_url {
        let mut meta = Map::new();
        meta.insert("action".to_string(), text_value("start"));
        params.insert("_meta".to_string(), Value::Object(meta));
    }
    let mut fields = Map::new();
    fields.insert("id".to_string(), Value::from(2));
    fields.insert("method".to_string(), text_value("authenticate"));
    fields.insert("params".to_string(), Value::Object(params));
    frame(fields)
}

fn logout_frame(method_name: &str) -> String {
    let mut fields = Map::new();
    fields.insert("id".to_string(), Value::from(3));
    fields.insert("method".to_string(), text_value(method_name));
    fields.insert("params".to_string(), Value::Object(Map::new()));
    frame(fields)
}

fn complete_frame(method_id: &str, attempt_id: &str) -> String {
    let mut meta = Map::new();
    meta.insert("action".to_string(), text_value("complete"));
    meta.insert("attemptId".to_string(), text_value(attempt_id));
    let mut params = Map::new();
    params.insert("methodId".to_string(), text_value(method_id));
    params.insert("_meta".to_string(), Value::Object(meta));
    let mut fields = Map::new();
    fields.insert("id".to_string(), Value::from(4));
    fields.insert("method".to_string(), text_value("authenticate"));
    fields.insert("params".to_string(), Value::Object(params));
    frame(fields)
}

fn initialize_frame(method_id: &str, has_on_sign_in_url: bool) -> String {
    let mut fs = Map::new();
    fs.insert("readTextFile".to_string(), Value::Bool(false));
    fs.insert("writeTextFile".to_string(), Value::Bool(false));
    let mut capabilities = Map::new();
    capabilities.insert("fs".to_string(), Value::Object(fs));
    capabilities.insert("terminal".to_string(), Value::Bool(false));
    if has_on_sign_in_url {
        let mut meta = Map::new();
        meta.insert(method_id.to_string(), Value::Bool(true));
        capabilities.insert("_meta".to_string(), Value::Object(meta));
    }
    let mut params = Map::new();
    params.insert("protocolVersion".to_string(), Value::from(1));
    params.insert(
        "clientCapabilities".to_string(),
        Value::Object(capabilities),
    );
    let mut client = Map::new();
    client.insert("name".to_string(), text_value("openbot"));
    client.insert("title".to_string(), text_value("OpenBot"));
    client.insert("version".to_string(), text_value("0.1.0"));
    params.insert("clientInfo".to_string(), Value::Object(client));
    let mut fields = Map::new();
    fields.insert("id".to_string(), Value::from(1));
    fields.insert("method".to_string(), text_value("initialize"));
    fields.insert("params".to_string(), Value::Object(params));
    frame(fields)
}

fn delegated_result<'a>(
    result: Option<&'a Value>,
    method_id: &str,
) -> Option<&'a Map<String, Value>> {
    let record = result?.as_object()?;
    let meta = record.get("_meta")?.as_object()?;
    meta.get(method_id)?.as_object()
}

fn network_pattern() -> &'static Regex {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?iu)\blookup [\w-]+(?:\.[\w-]+)+\.? on \S+: |\bdial (?:tcp|udp)[46]?\b|\bconnect: (?:connection refused|connection timed out|network is unreachable|no route to host)\b|\bi\/o timeout\b|\bno such host\b|\bserver misbehaving\b|\berror sending request for url\b|\bdns error\b|\btcp connect error\b|\bgetaddrinfo\b|\bfetch failed\b|\b(?:ENOTFOUND|EAI_AGAIN|ECONNREFUSED|ECONNRESET|ETIMEDOUT|ENETUNREACH|EHOSTUNREACH)\b")
            .expect("valid pattern")
    });
    &PATTERN
}

fn sign_in_error_action(error: &Value, logout_only: bool) -> Value {
    let raw = server_text(error);
    if logout_only {
        return action(
            2,
            vec![("e", text_value("lf")), ("t", null_or_text(raw.as_deref()))],
        );
    }
    if let Some(text) = raw.as_deref() {
        if text.contains("No browser is available here") {
            return action(2, vec![("e", text_value("nb")), ("t", Value::Null)]);
        }
        if !text.is_empty() && network_pattern().is_match(text) {
            return action(
                2,
                vec![("e", text_value("nt")), ("t", null_or_text(raw.as_deref()))],
            );
        }
    }
    action(
        2,
        vec![("e", text_value("fr")), ("t", null_or_text(raw.as_deref()))],
    )
}

fn fixed_error(key: &str, initialized: bool) -> Value {
    let mut fields = vec![
        ("e", text_value("fx")),
        ("q", text_value(key)),
        ("t", Value::Null),
    ];
    if initialized {
        fields.push(("i", Value::Bool(true)));
    }
    action(2, fields)
}

fn sign_in_line(input: &Map<String, Value>) -> Result<Value, String> {
    let line = text_field(input, "l")?;
    let method_id = text_field(input, "m")?;
    let has_on_sign_in_url = flag(input, "s");
    let logout_only = flag(input, "o");
    let logout = flag(input, "g");
    let sign_out_method = optional_text(input, "n");
    let parsed: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Ok(action(0, vec![])),
    };
    let Some(record) = parsed.as_object() else {
        return Ok(action(0, vec![]));
    };
    if record.get("method").and_then(Value::as_str).is_some() && record.contains_key("id") {
        let mut error = Map::new();
        error.insert("code".to_string(), Value::from(-32601));
        error.insert("message".to_string(), text_value("Method not found"));
        let mut fields = Map::new();
        fields.insert(
            "id".to_string(),
            record.get("id").cloned().unwrap_or(Value::Null),
        );
        fields.insert("error".to_string(), Value::Object(error));
        return Ok(action(1, vec![("f", frames_value(vec![frame(fields)]))]));
    }
    if record.contains_key("error")
        && record
            .get("id")
            .and_then(Value::as_f64)
            .is_some_and(|id| (1.0..=4.0).contains(&id))
    {
        return Ok(sign_in_error_action(
            &record.get("error").cloned().unwrap_or(Value::Null),
            logout_only,
        ));
    }
    if js_num_eq(record.get("id"), 1.0) {
        let result = record.get("result").and_then(Value::as_object);
        let auth_methods = result
            .and_then(|value| value.get("authMethods"))
            .and_then(Value::as_array);
        if !logout_only
            && let Some(methods) = auth_methods
            && !methods.iter().any(|method| {
                method
                    .as_object()
                    .and_then(|m| m.get("id"))
                    .and_then(Value::as_str)
                    == Some(method_id)
            })
        {
            return Ok(fixed_error("error.provider.acpSignInMethodMissing", true));
        }
        let logout_capability = result
            .and_then(|value| value.get("agentCapabilities"))
            .and_then(Value::as_object)
            .and_then(|caps| caps.get("auth"))
            .and_then(Value::as_object)
            .and_then(|auth| auth.get("logout"))
            .is_some_and(|value| value.as_object().is_some());
        if logout_only && sign_out_method.is_some() {
            let method = sign_out_method.unwrap_or("");
            return Ok(action(
                1,
                vec![
                    ("f", frames_value(vec![logout_frame(method)])),
                    ("i", Value::Bool(true)),
                ],
            ));
        }
        if logout_only && !logout_capability {
            return Ok(fixed_error("error.provider.acpSignOutFailed", true));
        }
        if (logout || logout_only) && logout_capability {
            return Ok(action(
                1,
                vec![
                    ("f", frames_value(vec![logout_frame("logout")])),
                    ("i", Value::Bool(true)),
                ],
            ));
        }
        return Ok(action(
            1,
            vec![
                (
                    "f",
                    frames_value(vec![auth_start_frame(method_id, has_on_sign_in_url)]),
                ),
                ("i", Value::Bool(true)),
            ],
        ));
    }
    if js_num_eq(record.get("id"), 3.0) {
        if logout_only {
            return Ok(action(
                3,
                vec![("s", Value::Bool(true)), ("f", frames_value(vec![]))],
            ));
        }
        return Ok(action(
            3,
            vec![
                ("s", Value::Bool(false)),
                (
                    "f",
                    frames_value(vec![auth_start_frame(method_id, has_on_sign_in_url)]),
                ),
            ],
        ));
    }
    if js_num_eq(record.get("id"), 2.0) && has_on_sign_in_url {
        let Some(meta) = delegated_result(record.get("result"), method_id) else {
            return Ok(fixed_error("error.provider.codeLoginNoLink", false));
        };
        let sign_in_url = meta.get("signInUrl").and_then(Value::as_str);
        let attempt_id = meta.get("attemptId").and_then(Value::as_str);
        let (Some(sign_in_url), Some(attempt_id)) = (sign_in_url, attempt_id) else {
            return Ok(fixed_error("error.provider.codeLoginNoLink", false));
        };
        return Ok(action(
            4,
            vec![
                ("u", text_value(sign_in_url)),
                ("a", text_value(attempt_id)),
                (
                    "f",
                    frames_value(vec![complete_frame(method_id, attempt_id)]),
                ),
            ],
        ));
    }
    if js_num_eq(record.get("id"), 4.0) {
        let status = delegated_result(record.get("result"), method_id)
            .and_then(|meta| meta.get("status"))
            .and_then(Value::as_str);
        if status == Some("completed") {
            return Ok(action(5, vec![]));
        }
        return Ok(fixed_error("error.provider.acpSignInFailed", false));
    }
    if js_num_eq(record.get("id"), 2.0) {
        return Ok(action(5, vec![]));
    }
    Ok(action(0, vec![]))
}

struct ParsedUrl {
    scheme: String,
    username: String,
    password: String,
    hostname: String,
    port: String,
    pathname: String,
    search_raw: String,
    search: String,
    hash_raw: String,
    hash: String,
    origin: String,
    href: String,
    before_query: String,
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for byte in text.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'*' | b'-' | b'.' | b'_');
        if keep {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

fn parse_query(search_raw: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for segment in search_raw.split('&') {
        if segment.is_empty() {
            continue;
        }
        let (key, value) = match segment.split_once('=') {
            Some((key, value)) => (key, value),
            None => (segment, ""),
        };
        let decoded_key = percent_decode(&key.replace('+', " "));
        let decoded_value = percent_decode(&value.replace('+', " "));
        entries.push((decoded_key, decoded_value));
    }
    entries
}

fn parse_url(input: &str) -> Option<ParsedUrl> {
    let trimmed = js_trim(input);
    let colon = trimmed.find(':')?;
    if colon == 0 {
        return None;
    }
    let scheme_raw = &trimmed[..colon];
    if !scheme_raw.chars().enumerate().all(|(index, ch)| {
        if index == 0 {
            ch.is_ascii_alphabetic()
        } else {
            ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')
        }
    }) {
        return None;
    }
    let scheme = format!("{}:", scheme_raw.to_ascii_lowercase());
    let rest = &trimmed[colon + 1..];
    if scheme != "http:" && scheme != "https:" {
        let hash_index = rest.find('#');
        let (before_hash, hash_raw) = match hash_index {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        let (path_and_query, search_raw) = match before_hash.find('?') {
            Some(index) => (&before_hash[..index], &before_hash[index + 1..]),
            None => (before_hash, ""),
        };
        let pathname = if path_and_query.starts_with('/') {
            path_and_query.to_string()
        } else if path_and_query.is_empty() {
            String::new()
        } else {
            format!("/{}", path_and_query)
        };
        let search = if search_raw.is_empty() {
            String::new()
        } else {
            format!("?{}", search_raw)
        };
        let hash = if hash_raw.len() > 1 {
            hash_raw.to_string()
        } else {
            String::new()
        };
        let href = format!("{}{}{}{}", scheme, pathname, search, hash_raw);
        let before_query = format!("{}://", scheme);
        return Some(ParsedUrl {
            scheme,
            username: String::new(),
            password: String::new(),
            hostname: String::new(),
            port: String::new(),
            pathname,
            search_raw: search_raw.to_string(),
            search,
            hash_raw: hash_raw.to_string(),
            hash,
            origin: "null".to_string(),
            href,
            before_query,
        });
    }
    let rest = rest.strip_prefix("//")?;
    let hash_index = rest.find('#');
    let (before_hash, hash_raw) = match hash_index {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    let authority_end = before_hash.find(['/', '?']).unwrap_or(before_hash.len());
    let authority = &before_hash[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let after_authority = &before_hash[authority_end..];
    let (authority_no_user, username, password) = match authority.rfind('@') {
        Some(index) => {
            let userinfo = &authority[..index];
            let host_part = &authority[index + 1..];
            let (user, pass) = match userinfo.split_once(':') {
                Some((user, pass)) => (user.to_string(), pass.to_string()),
                None => (userinfo.to_string(), String::new()),
            };
            (host_part, user, pass)
        }
        None => (authority, String::new(), String::new()),
    };
    let (hostname_raw, port_raw) = if authority_no_user.starts_with('[') {
        let close = authority_no_user.find(']')?;
        let host = &authority_no_user[..=close];
        let rest = &authority_no_user[close + 1..];
        if let Some(port) = rest.strip_prefix(':') {
            (host, port)
        } else if rest.is_empty() {
            (host, "")
        } else {
            return None;
        }
    } else if let Some(index) = authority_no_user.rfind(':') {
        (&authority_no_user[..index], &authority_no_user[index + 1..])
    } else {
        (authority_no_user, "")
    };
    if hostname_raw.is_empty() {
        return None;
    }
    let hostname = hostname_raw.to_ascii_lowercase();
    let mut port = if port_raw.is_empty() {
        String::new()
    } else {
        if !port_raw.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        let value: u32 = port_raw.parse().ok()?;
        if value > 65_535 {
            return None;
        }
        value.to_string()
    };
    if (scheme == "http:" && port == "80") || (scheme == "https:" && port == "443") {
        port.clear();
    }
    let (path_and_search, had_question) = match after_authority.find('?') {
        Some(index) => (&after_authority[..index], true),
        None => (after_authority, false),
    };
    let search_raw = if had_question {
        after_authority[index_after_question(after_authority)..].to_string()
    } else {
        String::new()
    };
    let pathname = if path_and_search.is_empty() {
        "/".to_string()
    } else if path_and_search.starts_with('/') {
        path_and_search.to_string()
    } else {
        format!("/{}", path_and_search)
    };
    let search = if search_raw.is_empty() {
        String::new()
    } else {
        format!("?{}", search_raw)
    };
    let hash = if hash_raw.len() > 1 {
        hash_raw.to_string()
    } else {
        String::new()
    };
    let userinfo = if username.is_empty() && password.is_empty() {
        String::new()
    } else if password.is_empty() {
        format!("{}@", username)
    } else {
        format!("{}:{}@", username, password)
    };
    let port_suffix = if port.is_empty() {
        String::new()
    } else {
        format!(":{}", port)
    };
    let before_query = format!(
        "{}//{}{}{}{}",
        scheme, userinfo, hostname, port_suffix, pathname
    );
    let query_suffix = if had_question {
        format!("?{}", search_raw)
    } else {
        String::new()
    };
    let href = format!("{}{}{}", before_query, query_suffix, hash_raw);
    let origin = if port.is_empty() {
        format!("{}//{}", scheme, hostname)
    } else {
        format!("{}//{}:{}", scheme, hostname, port)
    };
    Some(ParsedUrl {
        scheme,
        username,
        password,
        hostname,
        port,
        pathname,
        search_raw,
        search,
        hash_raw: hash_raw.to_string(),
        hash,
        origin,
        href,
        before_query,
    })
}

fn index_after_question(text: &str) -> usize {
    text.find('?').map_or(text.len(), |index| index + 1)
}

fn is_onboarding_url(url: &ParsedUrl) -> bool {
    if url.scheme != "http:" || url.hostname != "127.0.0.1" {
        return false;
    }
    let port_number = if url.port.is_empty() {
        0
    } else {
        url.port.parse::<u32>().unwrap_or(0)
    };
    if port_number < 1024 {
        return false;
    }
    if !url.username.is_empty()
        || !url.password.is_empty()
        || url.pathname != "/onboarding"
        || !url.hash.is_empty()
    {
        return false;
    }
    url.search == "?login=true&acpOnboarding=1" || url.search == "?acpOnboarding=1&login=true"
}

fn valid_sign_in_page(url: &ParsedUrl, site: &str) -> bool {
    if site == "google" {
        return url.origin == "https://accounts.google.com"
            && (url.pathname == "/o/oauth2/auth" || url.pathname == "/o/oauth2/v2/auth");
    }
    if site == "devin" {
        return url.origin == "https://app.devin.ai";
    }
    false
}

fn google_chooser_url(url: &ParsedUrl) -> String {
    let mut entries = parse_query(&url.search_raw);
    let prompt = entries
        .iter()
        .find(|(key, _)| key == "prompt")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let prompts: Vec<String> = prompt
        .split(' ')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    if prompts
        .iter()
        .any(|part| part == "select_account" || part == "none")
    {
        return url.href.clone();
    }
    let mut next_prompt = prompts;
    next_prompt.push("select_account".to_string());
    let joined = next_prompt.join(" ");
    let mut replaced = false;
    let mut entries_out: Vec<(String, String)> = Vec::new();
    for (key, value) in entries.drain(..) {
        if key == "prompt" {
            if !replaced {
                entries_out.push((key, joined.clone()));
                replaced = true;
            }
        } else {
            entries_out.push((key, value));
        }
    }
    if !replaced {
        entries_out.push(("prompt".to_string(), joined));
    }
    let serialized = entries_out
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<String>>()
        .join("&");
    format!("{}?{}{}", url.before_query, serialized, url.hash_raw)
}

fn sign_in_page(input: &Map<String, Value>) -> Result<Value, String> {
    let href = text_field(input, "u")?;
    let site = text_field(input, "s")?;
    let onboarding = flag(input, "o");
    let Some(url) = parse_url(href) else {
        return Ok(action(0, vec![]));
    };
    if !url.username.is_empty() || !url.password.is_empty() {
        return Ok(action(0, vec![]));
    }
    let allowed = site == "google" && onboarding && is_onboarding_url(&url);
    if !allowed && !valid_sign_in_page(&url, site) {
        return Ok(action(0, vec![]));
    }
    let target = if site == "google" && onboarding && is_onboarding_url(&url) {
        url.href.clone()
    } else if site == "google" {
        google_chooser_url(&url)
    } else {
        url.href.clone()
    };
    Ok(action(
        1,
        vec![("a", text_value(&url.href)), ("u", text_value(&target))],
    ))
}

fn onboarding_url(input: &Map<String, Value>) -> Result<Value, String> {
    let href = text_field(input, "u")?;
    Ok(Value::Bool(
        parse_url(href).is_some_and(|url| is_onboarding_url(&url)),
    ))
}

fn sign_in_open_failure_key(input: &Map<String, Value>) -> Result<Value, String> {
    let site = optional_text(input, "s");
    let platform = text_field(input, "p")?;
    let key = if site == Some("devin") {
        "error.provider.acpSignInFailed"
    } else if platform == "linux" {
        "error.provider.geminiBrowserUnavailable"
    } else {
        "error.provider.geminiBrowserOpenFailed"
    };
    Ok(text_value(key))
}

fn sign_in_writer_script(input: &Map<String, Value>) -> Result<Value, String> {
    let page_path = text_field(input, "p")?;
    let escaped = page_path.replace('\'', "'\\''");
    Ok(text_value(&format!(
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n",
        escaped
    )))
}

fn sign_in_timed_out_key(input: &Map<String, Value>) -> Result<Value, String> {
    let initialized = flag(input, "i");
    Ok(text_value(if initialized {
        "error.provider.acpSignInTimedOut"
    } else {
        "error.provider.acpSignInNoStart"
    }))
}

fn is_reserved_mcp_name(name: &str) -> bool {
    let lowered = js_trim(name).to_lowercase();
    lowered == "openbot" || lowered == "openbot_browser"
}

fn mcp_filter_configs(input: &Map<String, Value>) -> Result<Value, String> {
    let configs = input
        .get("c")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mode = text_field(input, "m")?;
    let computer_use_id = optional_text(input, "i").unwrap_or("");
    let mut out = Vec::new();
    for config in configs {
        let enabled = config
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let name = config.get("name").and_then(Value::as_str).unwrap_or("");
        let keep = match mode {
            "deferred" => {
                let id = config
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                enabled && id != computer_use_id
            }
            "opencode" => enabled && !is_reserved_mcp_name(name),
            _ => enabled && !is_reserved_mcp_name(name),
        };
        if keep {
            if mode != "usable" && config.get("id").and_then(Value::as_str).is_none() {
                return Err(invalid());
            }
            out.push(config.clone());
        }
    }
    Ok(Value::Array(out))
}

fn mcp_fingerprint_entries(input: &Map<String, Value>) -> Result<Value, String> {
    let configs = input
        .get("c")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(configs.len());
    for config in configs {
        let record = config.as_object().ok_or_else(invalid)?;
        let name = record
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let array_of_strings = |key: &str| -> Value {
            record
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .map(Value::Array)
                .unwrap_or_else(|| Value::Array(Vec::new()))
        };
        let key_list = |key: &str| -> Value {
            let mut keys = Vec::new();
            if let Some(items) = record.get(key).and_then(Value::as_array) {
                for item in items {
                    if let Some(key) = item.get("key").and_then(Value::as_str) {
                        keys.push(text_value(key));
                    }
                }
            }
            Value::Array(keys)
        };
        let mut pairs = Vec::new();
        for key in ["env", "headers"] {
            if let Some(items) = record.get(key).and_then(Value::as_array) {
                pairs.extend(items.iter().cloned());
            }
        }
        let mut entry = Map::new();
        for key in ["name", "transport", "command", "workingDirectory", "url"] {
            entry.insert(
                key.to_string(),
                record.get(key).cloned().unwrap_or(Value::Null),
            );
        }
        entry.insert("args".to_string(), array_of_strings("args"));
        entry.insert(
            "envPassthrough".to_string(),
            array_of_strings("envPassthrough"),
        );
        entry.insert("envKeys".to_string(), key_list("env"));
        entry.insert("headerKeys".to_string(), key_list("headers"));
        entry.insert(
            "enabled".to_string(),
            Value::Bool(record.get("enabled").and_then(Value::as_bool) == Some(true)),
        );
        entry.insert(
            "reserved".to_string(),
            Value::Bool(is_reserved_mcp_name(name)),
        );
        entry.insert("secretPairs".to_string(), Value::Array(pairs));
        out.push(Value::Object(entry));
    }
    Ok(Value::Array(out))
}

fn mcp_endpoint_result(input: &Map<String, Value>) -> Result<Value, String> {
    let config = input.get("c").cloned().ok_or_else(invalid)?;
    let endpoint = input
        .get("b")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    if endpoint.contains_key("error") {
        let mut out = Map::new();
        out.insert("config".to_string(), config);
        out.insert(
            "error".to_string(),
            endpoint.get("error").cloned().unwrap_or(Value::Null),
        );
        out.insert("reason".to_string(), text_value("unusable"));
        return Ok(Value::Object(out));
    }
    let mut out = Map::new();
    out.insert("config".to_string(), config);
    out.insert("command".to_string(), text_value(""));
    out.insert("args".to_string(), Value::Array(Vec::new()));
    out.insert("workingDirectory".to_string(), text_value(""));
    out.insert("path".to_string(), Value::Null);
    for (key, value) in endpoint {
        out.insert(key.clone(), value.clone());
    }
    Ok(Value::Object(out))
}

fn mcp_stdio_shape(input: &Map<String, Value>, catalog: bool) -> Result<Value, String> {
    let config = input.get("c").cloned().ok_or_else(invalid)?;
    let path = input.get("h").cloned().unwrap_or(Value::Null);
    let working_directory = text_field(input, "w")?;
    let mut out = Map::new();
    out.insert("config".to_string(), config.clone());
    if catalog {
        let command = input.get("i").ok_or_else(invalid)?;
        let command_name = command.get("command").cloned().ok_or_else(invalid)?;
        out.insert("command".to_string(), command_name);
        let mut args = command
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(config_args) = config.get("args").and_then(Value::as_array) {
            args.extend(config_args.iter().cloned());
        }
        out.insert("args".to_string(), Value::Array(args));
    } else {
        let command = text_field(input, "j")?;
        out.insert("command".to_string(), text_value(command));
        let args = config
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        out.insert("args".to_string(), Value::Array(args));
    }
    out.insert(
        "workingDirectory".to_string(),
        text_value(working_directory),
    );
    out.insert("path".to_string(), path);
    out.insert("url".to_string(), text_value(""));
    out.insert("authorization".to_string(), Value::Null);
    out.insert("proxied".to_string(), Value::Bool(false));
    Ok(Value::Object(out))
}

fn mcp_command_missing(input: &Map<String, Value>) -> Result<Value, String> {
    let config = input.get("c").cloned().ok_or_else(invalid)?;
    let error = input.get("e").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("config".to_string(), config);
    out.insert("error".to_string(), error);
    out.insert("reason".to_string(), text_value("command_not_found"));
    Ok(Value::Object(out))
}

fn windows_extensions(pathext: Option<&str>) -> Vec<String> {
    let raw = match pathext {
        Some(value) if !js_trim(value).is_empty() => value,
        _ => ".COM;.EXE;.BAT;.CMD",
    };
    raw.split(';')
        .map(|entry| js_trim(entry).to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .collect()
}

fn windows_path_entries(value: &str) -> Vec<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b';' {
            index += 1;
            continue;
        }
        let start = index;
        let mut segments = 0usize;
        while index < bytes.len() {
            if bytes[index] == b'"' {
                match bytes[index + 1..].iter().position(|byte| *byte == b'"') {
                    Some(close) => {
                        index += close + 2;
                        segments += 1;
                    }
                    None => break,
                }
            } else if bytes[index] != b';' {
                while index < bytes.len() && bytes[index] != b';' && bytes[index] != b'"' {
                    index += 1;
                }
                segments += 1;
            } else {
                break;
            }
        }
        if segments > 0 {
            let raw = &value[start..index];
            let cleaned: String = raw.chars().filter(|ch| *ch != '"').collect();
            out.push(js_trim(&cleaned).to_string());
        } else {
            index = start + 1;
        }
    }
    out
}

fn is_windows_runnable(path: &str, extensions: &[String]) -> bool {
    let last_dot = path.rfind('.');
    let last_sep = path.rfind(['\\', '/']).map_or(-1i64, |index| index as i64);
    match last_dot {
        Some(dot) if (dot as i64) > last_sep => {
            let suffix = path[dot..].to_ascii_lowercase();
            extensions.iter().any(|extension| extension == &suffix)
        }
        _ => false,
    }
}

fn windows_command_names(command: &str, pathext: Option<&str>) -> (Vec<String>, Vec<String>) {
    let extensions = windows_extensions(pathext);
    let names = if is_windows_runnable(command, &extensions) {
        vec![command.to_string()]
    } else {
        let mut out: Vec<String> = extensions
            .iter()
            .map(|extension| format!("{command}{extension}"))
            .collect();
        out.push(command.to_string());
        out
    };
    (names, extensions)
}

fn join_normalized(root: &str, name: &str, separator: &str) -> String {
    let windows = separator == "\\";
    let split_kind = |text: &str| -> Vec<String> {
        if windows {
            text.split(['/', '\\']).map(str::to_string).collect()
        } else {
            text.split('/').map(str::to_string).collect()
        }
    };
    let is_absolute = root.starts_with(separator) || (windows && root.starts_with('/'));
    let unc = windows
        && root
            .chars()
            .take(2)
            .filter(|ch| *ch == '/' || *ch == '\\')
            .count()
            == 2
        && root.len() >= 2;
    let mut segments = split_kind(root);
    segments.extend(split_kind(name));
    let mut out: Vec<String> = Vec::new();
    let mut reserved = 0usize;
    let mut skip = 0usize;
    if unc {
        let mut taken = 0;
        for segment in &segments {
            if taken == 2 {
                break;
            }
            if !segment.is_empty() {
                out.push(segment.clone());
                taken += 1;
                skip += 1;
            }
        }
        reserved = out.len();
    } else if windows && let Some(first) = segments.first() {
        let first_bytes = first.as_bytes();
        if first_bytes.len() == 2 && first_bytes[0].is_ascii_alphabetic() && first_bytes[1] == b':'
        {
            out.push(first.clone());
            reserved = 1;
            skip = 1;
        }
    }
    for segment in segments.iter().skip(skip) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if out.len() > reserved && out.last().is_some_and(|last| last != "..") {
                out.pop();
            } else if !is_absolute {
                out.push(segment.clone());
            }
            continue;
        }
        out.push(segment.clone());
    }
    let joined = out.join(separator);
    if unc {
        format!("{separator}{separator}{joined}")
    } else if is_absolute {
        format!("{separator}{joined}")
    } else {
        joined
    }
}

fn is_absolute_path(path: &str, windows: bool) -> bool {
    if !windows {
        return path.starts_with('/');
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn mcp_lookup_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let command = text_field(input, "c")?;
    let platform = text_field(input, "p")?;
    let windows = platform == "win32";
    if command.contains('/') || (windows && command.contains('\\')) {
        return Ok(json!({"n": true}));
    }
    let pathext = optional_text(input, "e");
    let path_env = optional_text(input, "v").unwrap_or("");
    let delimiter = text_field(input, "d")?;
    let delimiter_char = delimiter.chars().next().unwrap_or(':');
    let (names, extensions) = if windows {
        windows_command_names(command, pathext)
    } else {
        (vec![command.to_string()], Vec::new())
    };
    let dirs: Vec<String> = if windows {
        windows_path_entries(path_env)
    } else {
        path_env.split(delimiter_char).map(str::to_string).collect()
    };
    let separator = if windows { "\\" } else { "/" };
    let mut out_dirs: Vec<Value> = Vec::new();
    for dir in dirs {
        if !is_absolute_path(&dir, windows) {
            continue;
        }
        let mut out_names: Vec<Value> = Vec::new();
        for name in &names {
            let path = join_normalized(&dir, name, separator);
            let runnable = !windows || is_windows_runnable(&path, &extensions);
            out_names.push(json!({"p": path, "r": runnable}));
        }
        out_dirs.push(Value::Array(out_names));
    }
    Ok(json!({"d": out_dirs}))
}

fn flavor_predicate_kinds() -> Value {
    json!({
        "c": [
            "clineNotFound",
            "cursorNotFound",
            "kimiNotFound",
            "mistralNotFound",
            "ompNotFound"
        ],
        "b": [
            "hermesNotFound",
            "devinNotFound",
            "hermesSessionBusy",
            "hermesRevisionConflict",
            "hermesRefusal",
            "hermesGatewayLost",
            "hermesModelUnresolved",
            "kimiStale",
            "mistralConfigSetUnsaved"
        ]
    })
}

fn denied_write_line(input: &Map<String, Value>) -> Result<Value, String> {
    let message = text_field(input, "m")?;
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?iu)\bEPERM\b|operation not permitted|attempt to write a readonly database")
            .expect("valid pattern")
    });
    Ok(Value::Bool(PATTERN.is_match(message)))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let name = op.strip_prefix("acpMiscLogic.").ok_or_else(invalid)?;
    let value = match name {
        "signInLine" => sign_in_line(input)?,
        "signInInitializeFrame" => {
            text_value(&initialize_frame(text_field(input, "m")?, flag(input, "s")))
        }
        "signInPage" => sign_in_page(input)?,
        "signInOnboarding" => onboarding_url(input)?,
        "signInOpenFailureKey" => sign_in_open_failure_key(input)?,
        "signInWriterScript" => sign_in_writer_script(input)?,
        "signInTimedOutKey" => sign_in_timed_out_key(input)?,
        "signInDevinRelayed" => Value::Bool(text_field(input, "p")? == "linux"),
        "signInGoogleByOpenBot" => {
            Value::Bool(flag(input, "h") || text_field(input, "p")? != "win32")
        }
        "mcpFilterConfigs" => mcp_filter_configs(input)?,
        "mcpFingerprintEntries" => mcp_fingerprint_entries(input)?,
        "mcpEndpointResult" => mcp_endpoint_result(input)?,
        "mcpCatalogShape" => mcp_stdio_shape(input, true)?,
        "mcpCommandShape" => mcp_stdio_shape(input, false)?,
        "mcpCommandMissing" => mcp_command_missing(input)?,
        "deniedWriteLine" => denied_write_line(input)?,
        "mcpLookupPlan" => mcp_lookup_plan(input)?,
        "flavorPredicateKinds" => flavor_predicate_kinds(),
        _ => return Err(invalid()),
    };
    value_result(value)
}
