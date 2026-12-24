use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}
fn string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}
#[derive(Clone)]
struct UrlParts {
    scheme: String,
    username: String,
    password: Option<String>,
    host: String,
    port: Option<String>,
    pathname: String,
    search: String,
    hash: String,
}
fn url_parse(raw: &str) -> Option<UrlParts> {
    let (scheme, rest) = raw.split_once(':')?;
    if scheme.is_empty()
        || !scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
        || !scheme.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '+' || ch == '-' || ch == '.')
    {
        return None;
    }
    let scheme = scheme.to_lowercase();
    let special = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp" | "file");
    let mut username = String::new();
    let mut password: Option<String> = None;
    let mut host = String::new();
    let mut port: Option<String> = None;
    let mut tail = rest.to_string();
    if let Some(after_slashes) = rest.strip_prefix("//") {
        let authority_end = after_slashes.find(['/', '?', '#']).unwrap_or(after_slashes.len());
        let authority = &after_slashes[..authority_end];
        tail = after_slashes[authority_end..].to_string();
        let hostport = match authority.rsplit_once('@') {
            Some((userinfo, hp)) => {
                match userinfo.split_once(':') {
                    Some((user, pass)) => {
                        username = user.to_string();
                        password = Some(pass.to_string());
                    }
                    None => username = userinfo.to_string(),
                }
                hp.to_string()
            }
            None => authority.to_string(),
        };
        if let Some(stripped) = hostport.strip_prefix('[') {
            let end = stripped.find(']')?;
            host = format!("[{}]", &stripped[..end]);
            let after = &stripped[end + 1..];
            if let Some(port_text) = after.strip_prefix(':') {
                if !port_text.is_empty() {
                    port = Some(port_text.to_string());
                }
            }
        } else {
            match hostport.rsplit_once(':') {
                Some((name, port_text)) if !port_text.is_empty() && port_text.chars().all(|ch| ch.is_ascii_digit()) => {
                    host = name.to_string();
                    port = Some(port_text.to_string());
                }
                _ => host = hostport.clone(),
            }
        }
        if special && host.is_empty() && scheme != "file" {
            return None;
        }
    }
    let hash_index = tail.find('#');
    let before_hash = match hash_index {
        Some(index) => &tail[..index],
        None => tail.as_str(),
    };
    let hash = match hash_index {
        Some(index) => tail[index..].to_string(),
        None => String::new(),
    };
    let search_index = before_hash.find('?');
    let pathname = match search_index {
        Some(index) => before_hash[..index].to_string(),
        None => before_hash.to_string(),
    };
    let search = match search_index {
        Some(index) => before_hash[index..].to_string(),
        None => String::new(),
    };
    let pathname = if pathname.is_empty() && special {
        "/".to_string()
    } else {
        pathname
    };
    if special && !pathname.starts_with('/') {
        return None;
    }
    Some(UrlParts {
        scheme,
        username,
        password,
        host,
        port,
        pathname,
        search,
        hash,
    })
}
fn url_default_port(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        "ftp" => Some("21"),
        _ => None,
    }
}
fn url_effective_port(parts: &UrlParts) -> String {
    match &parts.port {
        Some(port) => {
            if url_default_port(&parts.scheme) == Some(port.as_str()) {
                String::new()
            } else {
                port.clone()
            }
        }
        None => String::new(),
    }
}
fn url_href(parts: &UrlParts) -> String {
    let mut out = format!("{}://", parts.scheme);
    if !parts.username.is_empty() || parts.password.is_some() {
        out.push_str(&parts.username);
        if let Some(password) = &parts.password {
            out.push(':');
            out.push_str(password);
        }
        out.push('@');
    }
    out.push_str(&parts.host);
    let port = url_effective_port(parts);
    if !port.is_empty() {
        out.push(':');
        out.push_str(&port);
    }
    out.push_str(&parts.pathname);
    out.push_str(&parts.search);
    out.push_str(&parts.hash);
    out
}
fn url_origin(parts: &UrlParts) -> String {
    let mut out = format!("{}://{}", parts.scheme, parts.host);
    let port = url_effective_port(parts);
    if !port.is_empty() {
        out.push(':');
        out.push_str(&port);
    }
    out
}
fn url_is_loopback(hostname: &str) -> bool {
    hostname == "localhost" || hostname == "127.0.0.1" || hostname == "[::1]"
}
fn url_is_secure(parts: &UrlParts) -> bool {
    parts.scheme == "https" || (parts.scheme == "http" && url_is_loopback(&parts.host))
}
fn url_normalize_resource(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let mut parts = url_parse(trimmed)?;
    if parts.scheme != "https" && !(parts.scheme == "http" && url_is_loopback(&parts.host)) {
        return None;
    }
    parts.hash = String::new();
    Some(url_href(&parts))
}
fn form_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}
fn form_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", byte)),
        }
    }
    out
}
fn url_params(search: &str) -> Vec<(String, String)> {
    let query = search.strip_prefix('?').unwrap_or(search);
    if query.is_empty() {
        return Vec::new();
    }
    query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) => (form_decode(name), form_decode(value)),
            None => (form_decode(pair), String::new()),
        })
        .collect()
}
fn url_params_set(params: &mut Vec<(String, String)>, name: &str, value: &str) {
    let mut replaced = false;
    let mut next: Vec<(String, String)> = Vec::new();
    for (key, old) in params.iter() {
        if key == name {
            if !replaced {
                next.push((key.clone(), value.to_string()));
                replaced = true;
            }
        } else {
            next.push((key.clone(), old.clone()));
        }
    }
    if !replaced {
        next.push((name.to_string(), value.to_string()));
    }
    *params = next;
}
fn url_params_has(params: &[(String, String)], name: &str) -> bool {
    params.iter().any(|(key, _)| key == name)
}
fn url_params_get<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}
fn url_with_search(parts: &UrlParts, params: &[(String, String)]) -> String {
    let mut next = parts.clone();
    if params.is_empty() {
        next.search = String::new();
    } else {
        let joined = params
            .iter()
            .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
            .collect::<Vec<String>>()
            .join("&");
        next.search = format!("?{}", joined);
    }
    url_href(&next)
}
fn op_text_map(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}
fn op_text(request: &Value, key: &str) -> String {
    request.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}
fn op_opt_text(request: &Value, key: &str) -> Option<String> {
    request.get(key).and_then(Value::as_str).map(|text| text.to_string())
}
fn op_bool_map(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}
fn op_bool(request: &Value, key: &str) -> bool {
    request.get(key) == Some(&Value::Bool(true))
}
fn op_normalize_resource(request: &Value) -> Result<Value, String> {
    let url = op_text(request, "url");
    match url_normalize_resource(&url) {
        Some(text) => string_result(text),
        None => string_result("null".to_string()),
    }
}
fn op_mcp_oauth_account_key(request: &Value) -> Result<Value, String> {
    let url = op_text(request, "url");
    let Some(resource) = url_normalize_resource(&url) else {
        return string_result("null".to_string());
    };
    match op_opt_text(request, "fragment").filter(|text| !text.is_empty()) {
        Some(fragment) => string_result(format!("{}{}", resource, fragment)),
        None => string_result(resource),
    }
}
fn op_mcp_oauth_server_url(request: &Value) -> Result<Value, String> {
    let key = op_text(request, "key");
    match url_normalize_resource(&key) {
        Some(text) => string_result(text),
        None => string_result(key),
    }
}
fn op_names_this_server(request: &Value) -> Result<Value, String> {
    let metadata = op_text(request, "metadataResource");
    let resource = op_text(request, "resource");
    let Some(configured) = url_parse(&metadata) else {
        return string_result("false".to_string());
    };
    let Some(requested_raw) = url_parse(&resource) else {
        return string_result("false".to_string());
    };
    let mut requested = requested_raw.clone();
    requested.hash = String::new();
    let allowed = url_origin(&requested) == url_origin(&configured)
        && requested.pathname.len() >= configured.pathname.len()
        && {
            let requested_path = if requested.pathname.ends_with('/') {
                requested.pathname.clone()
            } else {
                format!("{}/", requested.pathname)
            };
            let configured_path = if configured.pathname.ends_with('/') {
                configured.pathname.clone()
            } else {
                format!("{}/", configured.pathname)
            };
            requested_path.starts_with(&configured_path)
        };
    string_result(if allowed { "true".to_string() } else { "false".to_string() })
}
fn op_legacy_issuer(request: &Value) -> Result<Value, String> {
    match op_opt_text(request, "discoveryUrl") {
        None => string_result("null".to_string()),
        Some(url) => match url_parse(&url) {
            Some(parts) if url_is_secure(&parts) => string_result(url_href(&parts)),
            _ => string_result("null".to_string()),
        },
    }
}
fn op_has_unbound_credentials(request: &Value) -> Result<Value, String> {
    let record = request.get("record").and_then(Value::as_object).cloned().unwrap_or_default();
    let bad = |key: &str| -> bool {
        record.get(key).and_then(Value::as_object).map_or(false, |entry| {
            !entry.get("issuer").map_or(false, Value::is_string)
        })
    };
    let result = bad("client") || bad("tokens");
    string_result(if result { "true".to_string() } else { "false".to_string() })
}
fn op_credential_issuer(request: &Value) -> Result<Value, String> {
    if let Some(issuer) = op_opt_text(request, "credentialIssuer") {
        return string_result(issuer);
    }
    match op_opt_text(request, "discoveryUrl") {
        None => string_result("null".to_string()),
        Some(url) => match url_parse(&url) {
            Some(parts) if url_is_secure(&parts) => string_result(url_href(&parts)),
            _ => string_result("null".to_string()),
        },
    }
}
fn issuers_match(left: &str, right: &str) -> bool {
    let a = url_parse(left).map(|parts| url_href(&parts));
    let b = url_parse(right).map(|parts| url_href(&parts));
    match (a, b) {
        (Some(a), Some(b)) => {
            a == b
                || (a.ends_with('/') && &a[..a.len() - 1] == b)
                || (b.ends_with('/') && &b[..b.len() - 1] == a)
        }
        _ => left == right,
    }
}
fn op_issuers_match(request: &Value) -> Result<Value, String> {
    let matched = issuers_match(&op_text(request, "left"), &op_text(request, "right"));
    string_result(if matched { "true".to_string() } else { "false".to_string() })
}
fn op_describe_unusable_redirect_url(request: &Value) -> Result<Value, String> {
    let redirect_url = op_text(request, "redirectUrl");
    let Some(parts) = url_parse(&redirect_url) else {
        return string_result(format!(
            "\"{}\" is not a complete address, so no MCP sign-in can come back to it.",
            redirect_url
        ));
    };
    if parts.scheme == "http" {
        if url_is_loopback(&parts.host) {
            return string_result("null".to_string());
        }
        return string_result(format!(
            "\"{}\" is not on this machine, so an MCP sign-in would send the grant in clear text.",
            redirect_url
        ));
    }
    if parts.scheme == "https" {
        return string_result(format!(
            "\"{}\" is a web address, which an MCP authorization server will not send a grant to.",
            redirect_url
        ));
    }
    string_result("null".to_string())
}
fn op_with_server_prompt(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let Some(parts) = url_parse(&url_text) else {
        return string_result(url_text);
    };
    let params = url_params(&parts.search);
    let prompts: Vec<&str> = params.iter().filter(|(key, _)| key == "prompt").map(|(_, value)| value.as_str()).collect();
    if prompts.len() < 2 {
        return string_result(url_href(&parts));
    }
    let first = prompts[0].to_string();
    let mut next = params.clone();
    url_params_set(&mut next, "prompt", &first);
    string_result(url_with_search(&parts, &next))
}
fn op_with_app_scope(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let Some(app_scope) = op_opt_text(request, "appScope") else {
        return string_result(url_text);
    };
    let Some(parts) = url_parse(&url_text) else {
        return string_result(url_text);
    };
    let mut params = url_params(&parts.search);
    url_params_set(&mut params, "scope", &app_scope);
    if app_scope.split_whitespace().any(|part| part == "offline_access") && !url_params_has(&params, "prompt") {
        url_params_set(&mut params, "prompt", "consent");
    }
    string_result(url_with_search(&parts, &params))
}
fn scope_union_values(scopes: &[Option<String>]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for scope in scopes {
        if let Some(scope) = scope {
            for part in scope.split_whitespace() {
                let part = part.to_string();
                if !seen.contains(&part) {
                    seen.push(part);
                }
            }
        }
    }
    seen.join(" ")
}
fn op_scope_union(request: &Value) -> Result<Value, String> {
    let scopes: Vec<Option<String>> = match request.get("scopes") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(|text| text.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    string_result(scope_union_values(&scopes))
}
fn op_with_needed_scope(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let needed = op_opt_text(request, "needed");
    let granted = op_opt_text(request, "granted");
    let Some(parts) = url_parse(&url_text) else {
        return string_result(url_text);
    };
    let params = url_params(&parts.search);
    let base = url_params_get(&params, "scope").filter(|text| !text.is_empty()).map(|text| text.to_string()).or(granted);
    let Some(base) = base.filter(|text| !text.is_empty()) else {
        return string_result(url_href(&parts));
    };
    let Some(needed) = needed.filter(|text| !text.is_empty()) else {
        return string_result(url_href(&parts));
    };
    let mut next = params.clone();
    url_params_set(&mut next, "scope", &scope_union_values(&[Some(base), Some(needed)]));
    string_result(url_with_search(&parts, &next))
}
fn scope_with_offline_access(scope: Option<&str>, supported: &[String]) -> Option<String> {
    let scope = scope?;
    if scope.is_empty() || !supported.iter().any(|entry| entry == "offline_access") {
        return None;
    }
    if scope.split_whitespace().any(|part| part == "offline_access") {
        return None;
    }
    Some(format!("{} offline_access", scope))
}
fn op_scope_with_offline_access(request: &Value) -> Result<Value, String> {
    let supported: Vec<String> = match request.get("scopesSupported") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    match scope_with_offline_access(op_opt_text(request, "scope").as_deref(), &supported) {
        Some(text) => string_result(text),
        None => string_result("null".to_string()),
    }
}
fn op_with_offline_access(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let Some(parts) = url_parse(&url_text) else {
        return string_result(url_text);
    };
    let supported: Vec<String> = match request.get("scopesSupported") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let params = url_params(&parts.search);
    let scope = scope_with_offline_access(url_params_get(&params, "scope"), &supported);
    let Some(scope) = scope else {
        return string_result(url_href(&parts));
    };
    let mut next = params.clone();
    url_params_set(&mut next, "scope", &scope);
    if !url_params_has(&next, "prompt") {
        url_params_set(&mut next, "prompt", "consent");
    }
    string_result(url_with_search(&parts, &next))
}
fn op_registration_error_code(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_i64).unwrap_or(0);
    if status != 400 {
        return string_result("null".to_string());
    }
    let body = op_opt_text(request, "body");
    let Some(body) = body else {
        return string_result("null".to_string());
    };
    let parsed: Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(_) => return string_result("null".to_string()),
    };
    match parsed.as_object().and_then(|record| record.get("error")).and_then(Value::as_str) {
        Some(error) => string_result(error.to_string()),
        None => string_result("null".to_string()),
    }
}
fn op_localhost_redirect_url(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "redirectUrl");
    let Some(mut parts) = url_parse(&url_text) else {
        return string_result("null".to_string());
    };
    if parts.scheme != "http" || parts.host != "127.0.0.1" {
        return string_result("null".to_string());
    }
    parts.host = "localhost".to_string();
    string_result(url_href(&parts))
}
fn op_is_loopback_http(request: &Value) -> Result<Value, String> {
    match op_opt_text(request, "url").and_then(|url| url_parse(&url)) {
        Some(parts) => {
            let ok = parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
            string_result(if ok { "true".to_string() } else { "false".to_string() })
        }
        None => string_result("false".to_string()),
    }
}
fn op_callback_redirect_url(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "redirectUrl");
    let callback_path = op_text(request, "callbackPath");
    let Some(mut parts) = url_parse(&url_text) else {
        return string_result("null".to_string());
    };
    let loopback_http = parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
    if !loopback_http || parts.pathname == callback_path {
        return string_result("null".to_string());
    }
    parts.pathname = callback_path;
    parts.search = String::new();
    parts.hash = String::new();
    string_result(url_href(&parts))
}
fn op_registers_address(request: &Value) -> Result<Value, String> {
    let registered: Vec<String> = match request.get("registered") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let address = op_text(request, "address");
    if registered.contains(&address) {
        return string_result("true".to_string());
    }
    let Some(mut parts) = url_parse(&address) else {
        return string_result("false".to_string());
    };
    let loopback_http = parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
    if !loopback_http || parts.port.is_none() {
        return string_result("false".to_string());
    }
    parts.port = None;
    string_result(if registered.contains(&url_href(&parts)) {
        "true".to_string()
    } else {
        "false".to_string()
    })
}
fn op_with_google_offline_access(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let Some(parts) = url_parse(&url_text) else {
        return string_result(url_text);
    };
    if url_origin(&parts) != "https://accounts.google.com" {
        return string_result(url_href(&parts));
    }
    let mut params = url_params(&parts.search);
    if url_params_has(&params, "access_type") {
        return string_result(url_href(&parts));
    }
    url_params_set(&mut params, "access_type", "offline");
    if !url_params_has(&params, "prompt") {
        url_params_set(&mut params, "prompt", "consent");
    }
    string_result(url_with_search(&parts, &params))
}
fn op_is_authorization_url_safe(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let ok = match url_parse(&url_text) {
        Some(parts) => url_is_secure(&parts),
        None => false,
    };
    string_result(if ok { "true".to_string() } else { "false".to_string() })
}
fn op_is_json_object(request: &Value) -> Result<Value, String> {
    let body = op_text(request, "body");
    let ok = serde_json::from_str::<Value>(&body).map_or(false, |value| value.is_object());
    string_result(if ok { "true".to_string() } else { "false".to_string() })
}
fn op_without_hash(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    match url_parse(&url_text) {
        Some(mut parts) => {
            parts.hash = String::new();
            string_result(url_href(&parts))
        }
        None => {
            let cut = url_text.find('#').unwrap_or(url_text.len());
            string_result(url_text[..cut].to_string())
        }
    }
}

fn op_carries_credential(request: &Value) -> Result<Value, String> {
    let ok = op_bool(request, "hasBody") || op_bool(request, "hasAuthorization");
    string_result(if ok { "true".to_string() } else { "false".to_string() })
}

fn op_moves_to_own_www_host(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_i64).unwrap_or(0);
    if status != 307 && status != 308 {
        return string_result("false".to_string());
    }
    let from_url = op_text(request, "from");
    let to_url = op_text(request, "to");
    let (Some(from), Some(to)) = (url_parse(&from_url), url_parse(&to_url)) else {
        return string_result("false".to_string());
    };
    if from.scheme != "https" || to.scheme != "https" || url_effective_port(&from) != url_effective_port(&to) {
        return string_result("false".to_string());
    }
    if from.pathname != to.pathname || from.search != to.search {
        return string_result("false".to_string());
    }
    let own_www = |bare: &str, www: &str| -> bool { www == format!("www.{}", bare) && !bare.starts_with("www.") };
    let matched = own_www(&from.host, &to.host) || own_www(&to.host, &from.host);
    string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn op_is_secure_endpoint(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let ok = url_parse(&url_text).map_or(false, |parts| url_is_secure(&parts));
    string_result(if ok { "true".to_string() } else { "false".to_string() })
}

fn op_revocation_client(request: &Value) -> Result<Value, String> {
    let Some(issuer) = op_opt_text(request, "issuer").filter(|text| !text.is_empty()) else {
        return string_result("null".to_string());
    };
    if request.get("hasApp") == Some(&Value::Bool(true)) {
        if let Some(app_issuer) = op_opt_text(request, "appIssuer") {
            if !issuers_match(&app_issuer, &issuer) {
                return string_result("null".to_string());
            }
        }
        let mut out = Map::new();
        out.insert(
            "client_id".to_string(),
            Value::String(op_text(request, "appClientId")),
        );
        if let Some(secret) = op_opt_text(request, "appClientSecret").filter(|text| !text.is_empty()) {
            out.insert("client_secret".to_string(), Value::String(secret));
        }
        return string_result(Value::Object(out).to_string());
    }
    let client = request.get("client").cloned().unwrap_or(Value::Null);
    if client.is_null() {
        return string_result("null".to_string());
    }
    if let Some(client_issuer) = op_opt_text(request, "clientIssuer") {
        if !issuers_match(&client_issuer, &issuer) {
            return string_result("null".to_string());
        }
    }
    string_result(client.to_string())
}

fn op_revocation_endpoint(request: &Value) -> Result<Value, String> {
    if !op_bool(request, "hasMetadata") {
        return string_result("null".to_string());
    }
    let Some(endpoint) = op_opt_text(request, "endpoint") else {
        return string_result("null".to_string());
    };
    match url_parse(&endpoint) {
        Some(parts) => string_result(url_href(&parts)),
        None => string_result("null".to_string()),
    }
}

fn op_token_endpoint_auth_method(request: &Value) -> Result<Value, String> {
    let methods: Vec<String> = match request.get("methods") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    for method in ["none", "client_secret_post", "client_secret_basic"] {
        if methods.iter().any(|entry| entry == method) {
            let mut out = Map::new();
            out.insert(
                "token_endpoint_auth_method".to_string(),
                Value::String(method.to_string()),
            );
            return string_result(Value::Object(out).to_string());
        }
    }
    string_result("{}".to_string())
}

fn op_with_issued_secret_method(request: &Value) -> Result<Value, String> {
    let information = request.get("information").and_then(Value::as_object).cloned().unwrap_or_default();
    let has_secret = information
        .get("client_secret")
        .and_then(Value::as_str)
        .map_or(false, |text| !text.is_empty());
    if !has_secret || information.get("token_endpoint_auth_method").map_or(false, |value| value.as_str() == Some("none")) == false {
        return string_result(Value::Object(information).to_string());
    }
    let methods: Vec<String> = match request.get("methods") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let method = ["client_secret_post", "client_secret_basic"]
        .iter()
        .find(|name| methods.iter().any(|entry| entry == *name));
    match method {
        Some(method) => {
            let mut out = information.clone();
            out.insert(
                "token_endpoint_auth_method".to_string(),
                Value::String(method.to_string()),
            );
            string_result(Value::Object(out).to_string())
        }
        None => string_result(Value::Object(information).to_string()),
    }
}

fn op_error_kind(request: &Value) -> Result<Value, String> {
    match op_opt_text(request, "causeName") {
        Some(name) => string_result(name),
        None => string_result("unknown".to_string()),
    }
}

fn op_needs_new_grant(request: &Value) -> Result<Value, String> {
    let needed = request.get("neededScopePresent") == Some(&Value::Bool(true));
    let renewal = request.get("renewalFailedAtPresent") == Some(&Value::Bool(true));
    string_result(if needed || renewal {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

fn op_expiring_soon(request: &Value) -> Result<Value, String> {
    let seconds = request.get("expiresIn").and_then(Value::as_i64);
    let obtained = request.get("obtainedAt").and_then(Value::as_i64);
    let margin = request.get("marginMs").and_then(Value::as_i64).unwrap_or(0);
    let now = request.get("nowMs").and_then(Value::as_i64).unwrap_or(0);
    let soon = match (seconds, obtained) {
        (Some(seconds), Some(obtained)) => obtained + seconds * 1000 - margin <= now,
        _ => false,
    };
    string_result(if soon { "true".to_string() } else { "false".to_string() })
}

fn op_built_in_resource_key(request: &Value) -> Result<Value, String> {
    let url = op_text(request, "url");
    match url_normalize_resource(&url).and_then(|text| url_parse(&text)) {
        Some(parts) => {
            let path = parts.pathname.trim_end_matches('/');
            string_result(format!("{}{}", url_origin(&parts), path))
        }
        None => string_result("null".to_string()),
    }
}

fn op_built_in_mcp_clients(request: &Value) -> Result<Value, String> {
    let resource = op_text(request, "resource");
    let key = url_normalize_resource(&resource).and_then(|text| url_parse(&text)).map(|parts| {
        format!("{}{}", url_origin(&parts), parts.pathname.trim_end_matches('/'))
    });
    let Some(key) = key else {
        return string_result("[]".to_string());
    };
    let clients = request.get("clients").and_then(Value::as_array).cloned().unwrap_or_default();
    let matched: Vec<Value> = clients
        .iter()
        .filter(|client| {
            let Some(record) = client.as_object() else {
                return false;
            };
            let client_url = pi_client_resource(record);
            let client_key = url_normalize_resource(&client_url).and_then(|text| url_parse(&text)).map(|parts| {
                format!("{}{}", url_origin(&parts), parts.pathname.trim_end_matches('/'))
            });
            client_key.as_deref() == Some(key.as_str())
        })
        .cloned()
        .collect();
    string_result(Value::Array(matched).to_string())
}

fn pi_client_resource(record: &Map<String, Value>) -> String {
    record.get("resource").and_then(Value::as_str).unwrap_or("").to_string()
}

fn op_built_in_mcp_client(request: &Value) -> Result<Value, String> {
    let Some(issuer) = op_opt_text(request, "issuer") else {
        return string_result("null".to_string());
    };
    let clients = request.get("clients").and_then(Value::as_array).cloned().unwrap_or_default();
    let found = clients.iter().find(|client| {
        client
            .as_object()
            .map_or(false, |record| issuers_match(&op_text_map(record, "issuer"), &issuer))
    });
    match found {
        Some(client) => string_result(client.to_string()),
        None => string_result("null".to_string()),
    }
}

fn op_sign_in_app_redirect_url(request: &Value) -> Result<Value, String> {
    let resource = op_text(request, "resource");
    let own = op_text(request, "own");
    let key = url_normalize_resource(&resource).and_then(|text| url_parse(&text)).map(|parts| {
        format!("{}{}", url_origin(&parts), parts.pathname.trim_end_matches('/'))
    });
    if let Some(key) = key {
        let clients = request.get("clients").and_then(Value::as_array).cloned().unwrap_or_default();
        for client in &clients {
            if let Some(record) = client.as_object() {
                let client_key = url_normalize_resource(&pi_client_resource(record))
                    .and_then(|text| url_parse(&text))
                    .map(|parts| format!("{}{}", url_origin(&parts), parts.pathname.trim_end_matches('/')));
                if client_key.as_deref() == Some(key.as_str()) {
                    return string_result(op_text_map(record, "redirectUrl"));
                }
            }
        }
    }
    string_result(own)
}

fn op_refresh_can_pass(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let pass = !op_bool_map(&f, "isOAuthError")
        || op_bool_map(&f, "isServerError")
        || op_bool_map(&f, "isTemporarilyUnavailable")
        || op_bool_map(&f, "isTooManyRequests");
    string_result(if pass { "true".to_string() } else { "false".to_string() })
}

fn mo_op_keep_non_null(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for entry in entries {
            if entry.get("value").map_or(false, Value::is_null) {
                continue;
            }
            out.push(Value::Array(vec![
                Value::String(entry.get("key").and_then(Value::as_str).unwrap_or("").to_string()),
                entry.get("value").cloned().unwrap_or(Value::Null),
            ]));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn mo_op_client_information(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let starred = |action: &str, client: Value| {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String(action.to_string()));
        out.insert("client".to_string(), client);
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Object(out));
        Ok(Value::Object(result))
    };
    let action_only = |action: &str| starred(action, Value::Null);
    if flag("hasApp") {
        let issuer = record.get("issuer").and_then(Value::as_str).map(|text| text.to_string());
        if issuer.is_some() && record.get("activeIssuer").and_then(Value::as_str).is_some() && !flag("issuersMatch") {
            return action_only("throw-issuer");
        }
        if flag("appRefused") {
            return action_only("throw-refused");
        }
        let app = record.get("app").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut client = Map::new();
        client.insert(
            "client_id".to_string(),
            Value::String(app.get("clientId").and_then(Value::as_str).unwrap_or("").to_string()),
        );
        if let Some(secret) = app.get("clientSecret").and_then(Value::as_str) {
            client.insert("client_secret".to_string(), Value::String(secret.to_string()));
        }
        client.insert(
            "redirect_uris".to_string(),
            Value::Array(vec![Value::String(text_of("appRedirectUri"))]),
        );
        if let Some(issuer_text) = issuer {
            client.insert("issuer".to_string(), Value::String(issuer_text));
        }
        return starred("app", Value::Object(client));
    }
    if let Some(built_in) = record.get("builtIn").and_then(Value::as_object) {
        let mut client = Map::new();
        client.insert(
            "client_id".to_string(),
            built_in.get("clientId").cloned().unwrap_or(Value::Null),
        );
        client.insert(
            "redirect_uris".to_string(),
            Value::Array(vec![built_in.get("redirectUrl").cloned().unwrap_or(Value::Null)]),
        );
        client.insert(
            "token_endpoint_auth_method".to_string(),
            Value::String("none".to_string()),
        );
        client.insert("issuer".to_string(), built_in.get("issuer").cloned().unwrap_or(Value::Null));
        return starred("builtIn", Value::Object(client));
    }
    if !flag("hasClient") {
        if flag("exchangingCode") {
            return action_only("throw-client-refused");
        }
        return action_only("register");
    }
    let metadata_client = flag("metadataClient");
    if !flag("hasState") || flag("exchangingCode") {
        return starred("client", record.get("client").cloned().unwrap_or(Value::Null));
    }
    if metadata_client && flag("discoveryHasRegistration") {
        return action_only("register");
    }
    if flag("retryPresent") && !metadata_client && !flag("retryRegistered") {
        return action_only("register");
    }
    let checks_first = !flag("retryPresent") && !metadata_client;
    if checks_first && (flag("openedElsewhere") || flag("neverSignedIn")) && !flag("firstAddressRegistered") {
        return action_only("register");
    }
    starred("client", record.get("client").cloned().unwrap_or(Value::Null))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "clientInformation" => mo_op_client_information(&request),
        "withoutNullFields" => mo_op_keep_non_null(&request),
        "normalizeResource" => op_normalize_resource(&request),
        "mcpOAuthAccountKey" => op_mcp_oauth_account_key(&request),
        "mcpOAuthServerUrl" => op_mcp_oauth_server_url(&request),
        "namesThisServer" => op_names_this_server(&request),
        "legacyIssuer" => op_legacy_issuer(&request),
        "hasUnboundCredentials" => op_has_unbound_credentials(&request),
        "credentialIssuer" => op_credential_issuer(&request),
        "issuersMatch" => op_issuers_match(&request),
        "describeUnusableRedirectUrl" => op_describe_unusable_redirect_url(&request),
        "withServerPrompt" => op_with_server_prompt(&request),
        "withAppScope" => op_with_app_scope(&request),
        "scopeUnion" => op_scope_union(&request),
        "withNeededScope" => op_with_needed_scope(&request),
        "withOfflineAccess" => op_with_offline_access(&request),
        "registrationErrorCode" => op_registration_error_code(&request),
        "localhostRedirectUrl" => op_localhost_redirect_url(&request),
        "isLoopbackHttp" => op_is_loopback_http(&request),
        "callbackRedirectUrl" => op_callback_redirect_url(&request),
        "registersAddress" => op_registers_address(&request),
        "scopeWithOfflineAccess" => op_scope_with_offline_access(&request),
        "withGoogleOfflineAccess" => op_with_google_offline_access(&request),
        "isAuthorizationUrlSafe" => op_is_authorization_url_safe(&request),
        "isJsonObject" => op_is_json_object(&request),
        "withoutHash" => op_without_hash(&request),
        "carriesCredential" => op_carries_credential(&request),
        "movesToOwnWwwHost" => op_moves_to_own_www_host(&request),
        "isSecureEndpoint" => op_is_secure_endpoint(&request),
        "revocationClient" => op_revocation_client(&request),
        "revocationEndpoint" => op_revocation_endpoint(&request),
        "tokenEndpointAuthMethod" => op_token_endpoint_auth_method(&request),
        "withIssuedSecretMethod" => op_with_issued_secret_method(&request),
        "errorKind" => op_error_kind(&request),
        "needsNewGrant" => op_needs_new_grant(&request),
        "expiringSoon" => op_expiring_soon(&request),
        "builtInResourceKey" => op_built_in_resource_key(&request),
        "builtInMcpClients" => op_built_in_mcp_clients(&request),
        "builtInMcpClient" => op_built_in_mcp_client(&request),
        "signInAppRedirectUrl" => op_sign_in_app_redirect_url(&request),
        "refreshCanPass" => op_refresh_can_pass(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_oauth_provider_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_oauth_provider_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return 3;
    }
    let request_text = unsafe { CStr::from_ptr(request) }.to_string_lossy();
    let response: Result<String, String> = match serde_json::from_str::<Value>(request_text.trim_end_matches('\n')) {
        Ok(value) => match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        },
        Err(_) => Ok(serde_json::json!({ "ok": false, "code": invalid() }).to_string()),
    };
    let text = match response {
        Ok(text) => text,
        Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
    };
    let bytes = text.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
        out.add(bytes.len()).write(0);
    }
    0
}
