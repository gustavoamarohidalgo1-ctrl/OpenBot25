use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

const MCP_CLIENT_METADATA_URL: &str = "https://openbot.run/oauth/mcp-client.json";
const MCP_CLIENT_NAME: &str = "OpenBot";
const MCP_OAUTH_CALLBACK_PATH: &str = "/callback";
const BUILT_IN_MCP_CLIENTS: [(&str, &str, &str, &str); 1] = [(
    "https://mcp.facebook.com/ads",
    "https://www.facebook.com/ads",
    "1479376854168579",
    "https://openbot.run/oauth/mcp-callback",
)];

fn invalid() -> String {
    "invalidRequest".to_string()
}
fn string_result(text: String) -> Result<Value, String> {
    Ok(Value::String(text))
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
        if special && authority.contains('\\') {
            return None;
        }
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
            host = format!("[{}]", stripped[..end].to_ascii_lowercase());
            let after = &stripped[end + 1..];
            if let Some(port_text) = after.strip_prefix(':')
                && !port_text.is_empty() {
                    let parsed_port = port_text.parse::<u16>().ok()?;
                    port = Some(parsed_port.to_string());
                }
        } else {
            match hostport.rsplit_once(':') {
                Some((name, port_text)) if !port_text.is_empty() && port_text.chars().all(|ch| ch.is_ascii_digit()) => {
                    let parsed_port = port_text.parse::<u16>().ok()?;
                    host = name.to_ascii_lowercase();
                    port = Some(parsed_port.to_string());
                }
                _ => host = hostport.to_ascii_lowercase(),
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
fn bool_result(value: bool) -> Result<Value, String> {
    Ok(Value::Bool(value))
}
fn number_result(value: i64) -> Result<Value, String> {
    Ok(Value::from(value))
}
fn nullable_text_result(value: Option<String>) -> Result<Value, String> {
    Ok(value.map_or(Value::Null, Value::String))
}
fn json_text_result(value: &Value) -> Result<Value, String> {
    Ok(value.clone())
}
fn text_array(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}
fn record_object(request: &Value, key: &str) -> Map<String, Value> {
    request
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}
fn optional_record(request: &Value, key: &str) -> Option<Value> {
    request.get(key).filter(|value| !value.is_null()).cloned()
}
fn map_optional_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(str::to_string)
}
fn map_truthy_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}
fn map_defined(record: &Map<String, Value>, key: &str) -> bool {
    record.contains_key(key)
}
fn localhost_redirect_url(redirect_url: &str) -> Option<String> {
    let mut parts = url_parse(redirect_url)?;
    if parts.scheme != "http" || parts.host != "127.0.0.1" {
        return None;
    }
    parts.host = "localhost".to_string();
    Some(url_href(&parts))
}
fn callback_redirect_url(redirect_url: &str, callback_path: &str) -> Option<String> {
    let mut parts = url_parse(redirect_url)?;
    let loopback_http =
        parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
    if !loopback_http || parts.pathname == callback_path {
        return None;
    }
    parts.pathname = callback_path.to_string();
    parts.search = String::new();
    parts.hash = String::new();
    Some(url_href(&parts))
}
fn is_loopback_http_url(url: &str) -> bool {
    url_parse(url).is_some_and(|parts| {
        parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost")
    })
}
fn registers_address(registered: &[String], address: &str) -> bool {
    if registered.iter().any(|entry| entry == address) {
        return true;
    }
    let Some(mut parts) = url_parse(address) else {
        return false;
    };
    let loopback_http =
        parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
    if !loopback_http || parts.port.is_none() {
        return false;
    }
    parts.port = None;
    registered.iter().any(|entry| entry == &url_href(&parts))
}
fn resource_key(url: &str) -> Option<String> {
    let normalized = url_normalize_resource(url)?;
    let parts = url_parse(&normalized)?;
    Some(format!(
        "{}{}",
        url_origin(&parts),
        parts.pathname.trim_end_matches('/')
    ))
}
fn built_in_clients_value() -> Value {
    Value::Array(
        BUILT_IN_MCP_CLIENTS
            .iter()
            .map(|(resource, issuer, client_id, redirect_url)| {
                json!({
                    "resource": resource,
                    "issuer": issuer,
                    "clientId": client_id,
                    "redirectUrl": redirect_url,
                })
            })
            .collect(),
    )
}
fn built_in_client_tuple(
    resource: &str,
    issuer: Option<&str>,
) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    let issuer = issuer?;
    let key = resource_key(resource)?;
    BUILT_IN_MCP_CLIENTS
        .iter()
        .find(|(built_resource, built_issuer, _, _)| {
            resource_key(built_resource).as_deref() == Some(key.as_str())
                && issuers_match(built_issuer, issuer)
        })
        .copied()
}
fn sign_in_app_redirect_url_for(resource: &str, own: &str) -> String {
    if let Some(key) = resource_key(resource) {
        for client in BUILT_IN_MCP_CLIENTS {
            if resource_key(client.0).as_deref() == Some(key.as_str()) {
                return client.3.to_string();
            }
        }
    }
    own.to_string()
}
fn with_server_prompt_url(url_text: &str) -> String {
    let Some(parts) = url_parse(url_text) else {
        return url_text.to_string();
    };
    let params = url_params(&parts.search);
    let prompts: Vec<&str> = params
        .iter()
        .filter(|(key, _)| key == "prompt")
        .map(|(_, value)| value.as_str())
        .collect();
    if prompts.len() < 2 {
        return url_href(&parts);
    }
    let first = prompts[0].to_string();
    let mut next = params.clone();
    url_params_set(&mut next, "prompt", &first);
    url_with_search(&parts, &next)
}
fn with_app_scope_url(url_text: &str, app_scope: Option<&str>) -> String {
    let Some(app_scope) = app_scope else {
        return url_text.to_string();
    };
    let Some(parts) = url_parse(url_text) else {
        return url_text.to_string();
    };
    let mut params = url_params(&parts.search);
    url_params_set(&mut params, "scope", app_scope);
    if app_scope.split_whitespace().any(|part| part == "offline_access")
        && !url_params_has(&params, "prompt")
    {
        url_params_set(&mut params, "prompt", "consent");
    }
    url_with_search(&parts, &params)
}
fn with_needed_scope_url(url_text: &str, needed: Option<&str>, granted: Option<&str>) -> String {
    let Some(parts) = url_parse(url_text) else {
        return url_text.to_string();
    };
    let params = url_params(&parts.search);
    let base = url_params_get(&params, "scope")
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .or_else(|| granted.map(str::to_string));
    let Some(base) = base.filter(|text| !text.is_empty()) else {
        return url_href(&parts);
    };
    let Some(needed) = needed.filter(|text| !text.is_empty()) else {
        return url_href(&parts);
    };
    let mut next = params.clone();
    url_params_set(
        &mut next,
        "scope",
        &scope_union_values(&[Some(base), Some(needed.to_string())]),
    );
    url_with_search(&parts, &next)
}
fn with_offline_access_url(url_text: &str, supported: &[String]) -> String {
    let Some(parts) = url_parse(url_text) else {
        return url_text.to_string();
    };
    let params = url_params(&parts.search);
    let scope = scope_with_offline_access(url_params_get(&params, "scope"), supported);
    let Some(scope) = scope else {
        return url_href(&parts);
    };
    let mut next = params.clone();
    url_params_set(&mut next, "scope", &scope);
    if !url_params_has(&next, "prompt") {
        url_params_set(&mut next, "prompt", "consent");
    }
    url_with_search(&parts, &next)
}
fn with_google_offline_access_url(url_text: &str) -> String {
    let Some(parts) = url_parse(url_text) else {
        return url_text.to_string();
    };
    if url_origin(&parts) != "https://accounts.google.com" {
        return url_href(&parts);
    }
    let mut params = url_params(&parts.search);
    if url_params_has(&params, "access_type") {
        return url_href(&parts);
    }
    url_params_set(&mut params, "access_type", "offline");
    if !url_params_has(&params, "prompt") {
        url_params_set(&mut params, "prompt", "consent");
    }
    url_with_search(&parts, &params)
}
fn token_endpoint_auth_method_value(methods: &[String]) -> Map<String, Value> {
    let mut out = Map::new();
    for method in ["none", "client_secret_post", "client_secret_basic"] {
        if methods.iter().any(|entry| entry == method) {
            out.insert(
                "token_endpoint_auth_method".to_string(),
                Value::String(method.to_string()),
            );
            break;
        }
    }
    out
}
fn with_issued_secret_method_value(
    information: &Map<String, Value>,
    methods: &[String],
) -> Map<String, Value> {
    let has_secret = information
        .get("client_secret")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    if !has_secret
        || information
            .get("token_endpoint_auth_method")
            .and_then(Value::as_str)
            != Some("none")
    {
        return information.clone();
    }
    let method = ["client_secret_post", "client_secret_basic"]
        .iter()
        .find(|name| methods.iter().any(|entry| entry == *name));
    match method {
        Some(method) => {
            let mut out = information.clone();
            out.insert(
                "token_endpoint_auth_method".to_string(),
                Value::String((*method).to_string()),
            );
            out
        }
        None => information.clone(),
    }
}
fn credential_issuer_inner(
    credential_issuer: Option<&str>,
    discovery_url: Option<&str>,
) -> Option<String> {
    if let Some(issuer) = credential_issuer {
        return Some(issuer.to_string());
    }
    let url = discovery_url?;
    let parts = url_parse(url)?;
    if url_is_secure(&parts) {
        Some(url_href(&parts))
    } else {
        None
    }
}
fn has_unbound_credentials_inner(record: &Map<String, Value>) -> bool {
    let bad = |key: &str| -> bool {
        record.get(key).and_then(Value::as_object).is_some_and(|entry| {
            !entry.get("issuer").is_some_and(Value::is_string)
        })
    };
    bad("client") || bad("tokens")
}
fn revocation_client_inner(
    issuer: Option<&str>,
    has_app: bool,
    app_issuer: Option<&str>,
    app_client_id: &str,
    app_client_secret: Option<&str>,
    client_issuer: Option<&str>,
    client: Option<&Value>,
) -> Option<Value> {
    let issuer = issuer.filter(|text| !text.is_empty())?;
    if has_app {
        if let Some(app_issuer) = app_issuer
            && !issuers_match(app_issuer, issuer)
        {
            return None;
        }
        let mut out = Map::new();
        out.insert(
            "client_id".to_string(),
            Value::String(app_client_id.to_string()),
        );
        if let Some(secret) = app_client_secret.filter(|text| !text.is_empty()) {
            out.insert("client_secret".to_string(), Value::String(secret.to_string()));
        }
        return Some(Value::Object(out));
    }
    let client = client?.clone();
    if client.is_null() {
        return None;
    }
    if let Some(client_issuer) = client_issuer
        && !issuers_match(client_issuer, issuer)
    {
        return None;
    }
    Some(client)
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
        None => Ok(Value::Null),
    }
}
fn op_mcp_oauth_account_key(request: &Value) -> Result<Value, String> {
    let url = op_text(request, "url");
    let Some(resource) = url_normalize_resource(&url) else {
        return Ok(Value::Null);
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
    bool_result(names_this_server_match(&metadata, &resource))
}
fn op_legacy_issuer(request: &Value) -> Result<Value, String> {
    match op_opt_text(request, "discoveryUrl") {
        None => Ok(Value::Null),
        Some(url) => match url_parse(&url) {
            Some(parts) if url_is_secure(&parts) => string_result(url_href(&parts)),
            _ => Ok(Value::Null),
        },
    }
}
fn op_has_unbound_credentials(request: &Value) -> Result<Value, String> {
    let record = request.get("record").and_then(Value::as_object).cloned().unwrap_or_default();
    let result = has_unbound_credentials_inner(&record);
    bool_result(result)
}
fn op_credential_issuer(request: &Value) -> Result<Value, String> {
    if let Some(issuer) = op_opt_text(request, "credentialIssuer") {
        return string_result(issuer);
    }
    match op_opt_text(request, "discoveryUrl") {
        None => Ok(Value::Null),
        Some(url) => match url_parse(&url) {
            Some(parts) if url_is_secure(&parts) => string_result(url_href(&parts)),
            _ => Ok(Value::Null),
        },
    }
}
fn issuers_match(left: &str, right: &str) -> bool {
    let a = url_parse(left).map(|parts| url_href(&parts));
    let b = url_parse(right).map(|parts| url_href(&parts));
    match (a, b) {
        (Some(a), Some(b)) => {
            a == b
                || (a.ends_with('/') && a[..a.len() - 1] == b)
                || (b.ends_with('/') && b[..b.len() - 1] == a)
        }
        _ => left == right,
    }
}
fn op_issuers_match(request: &Value) -> Result<Value, String> {
    let matched = issuers_match(&op_text(request, "left"), &op_text(request, "right"));
    bool_result(matched)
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
            return Ok(Value::Null);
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
    Ok(Value::Null)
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
    for scope in scopes.iter().flatten() {
        for part in scope.split_whitespace() {
            let part = part.to_string();
            if !seen.contains(&part) {
                seen.push(part);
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
        None => Ok(Value::Null),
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
        return Ok(Value::Null);
    }
    let body = op_opt_text(request, "body");
    let Some(body) = body else {
        return Ok(Value::Null);
    };
    let parsed: Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(_) => return Ok(Value::Null),
    };
    match parsed.as_object().and_then(|record| record.get("error")).and_then(Value::as_str) {
        Some(error) => string_result(error.to_string()),
        None => Ok(Value::Null),
    }
}
fn op_localhost_redirect_url(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "redirectUrl");
    let Some(mut parts) = url_parse(&url_text) else {
        return Ok(Value::Null);
    };
    if parts.scheme != "http" || parts.host != "127.0.0.1" {
        return Ok(Value::Null);
    }
    parts.host = "localhost".to_string();
    string_result(url_href(&parts))
}
fn op_is_loopback_http(request: &Value) -> Result<Value, String> {
    let ok = op_opt_text(request, "url")
        .is_some_and(|url| is_loopback_http_url(&url));
    bool_result(ok)
}
fn op_callback_redirect_url(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "redirectUrl");
    let callback_path = op_text(request, "callbackPath");
    let Some(mut parts) = url_parse(&url_text) else {
        return Ok(Value::Null);
    };
    let loopback_http = parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
    if !loopback_http || parts.pathname == callback_path {
        return Ok(Value::Null);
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
        return bool_result(true);
    }
    let Some(mut parts) = url_parse(&address) else {
        return bool_result(false);
    };
    let loopback_http = parts.scheme == "http" && (parts.host == "127.0.0.1" || parts.host == "localhost");
    if !loopback_http || parts.port.is_none() {
        return bool_result(false);
    }
    parts.port = None;
    bool_result(registered.contains(&url_href(&parts)))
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
    bool_result(ok)
}
fn op_is_json_object(request: &Value) -> Result<Value, String> {
    let body = op_text(request, "body");
    let ok = serde_json::from_str::<Value>(&body).is_ok_and(|value| value.is_object());
    bool_result(ok)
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
    bool_result(ok)
}

fn op_moves_to_own_www_host(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_i64).unwrap_or(0);
    if status != 307 && status != 308 {
        return bool_result(false);
    }
    let from_url = op_text(request, "from");
    let to_url = op_text(request, "to");
    let (Some(from), Some(to)) = (url_parse(&from_url), url_parse(&to_url)) else {
        return bool_result(false);
    };
    if from.scheme != "https" || to.scheme != "https" || url_effective_port(&from) != url_effective_port(&to) {
        return bool_result(false);
    }
    if from.pathname != to.pathname || from.search != to.search {
        return bool_result(false);
    }
    let own_www = |bare: &str, www: &str| -> bool { www == format!("www.{}", bare) && !bare.starts_with("www.") };
    let matched = own_www(&from.host, &to.host) || own_www(&to.host, &from.host);
    bool_result(matched)
}

fn op_is_secure_endpoint(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let ok = url_parse(&url_text).is_some_and(|parts| url_is_secure(&parts));
    bool_result(ok)
}

fn op_revocation_client(request: &Value) -> Result<Value, String> {
    let Some(issuer) = op_opt_text(request, "issuer").filter(|text| !text.is_empty()) else {
        return Ok(Value::Null);
    };
    if request.get("hasApp") == Some(&Value::Bool(true)) {
        if let Some(app_issuer) = op_opt_text(request, "appIssuer")
            && !issuers_match(&app_issuer, &issuer) {
                return Ok(Value::Null);
            }
        let mut out = Map::new();
        out.insert(
            "client_id".to_string(),
            Value::String(op_text(request, "appClientId")),
        );
        if let Some(secret) = op_opt_text(request, "appClientSecret").filter(|text| !text.is_empty()) {
            out.insert("client_secret".to_string(), Value::String(secret));
        }
        return Ok(Value::Object(out));
    }
    let client = request.get("client").cloned().unwrap_or(Value::Null);
    if client.is_null() {
        return Ok(Value::Null);
    }
    if let Some(client_issuer) = op_opt_text(request, "clientIssuer")
        && !issuers_match(&client_issuer, &issuer) {
            return Ok(Value::Null);
        }
    Ok(client)
}

fn op_revocation_endpoint(request: &Value) -> Result<Value, String> {
    if let Some(metadata) = request.get("metadata") {
        let endpoint = metadata
            .as_object()
            .and_then(|value| value.get("revocation_endpoint"))
            .and_then(Value::as_str);
        return match endpoint.and_then(url_parse) {
            Some(parts) => string_result(url_href(&parts)),
            None => Ok(Value::Null),
        };
    }
    if !op_bool(request, "hasMetadata") {
        return Ok(Value::Null);
    }
    let Some(endpoint) = op_opt_text(request, "endpoint") else {
        return Ok(Value::Null);
    };
    match url_parse(&endpoint) {
        Some(parts) => string_result(url_href(&parts)),
        None => Ok(Value::Null),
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
            return Ok(Value::Object(out));
        }
    }
    Ok(Value::Object(Map::new()))
}

fn op_with_issued_secret_method(request: &Value) -> Result<Value, String> {
    let information = request.get("information").and_then(Value::as_object).cloned().unwrap_or_default();
    let has_secret = information
        .get("client_secret")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    if !has_secret || !information.get("token_endpoint_auth_method").is_some_and(|value| value.as_str() == Some("none")) {
        return Ok(Value::Object(information));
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
            Ok(Value::Object(out))
        }
        None => Ok(Value::Object(information)),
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
    bool_result(needed || renewal)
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
    bool_result(soon)
}

fn op_built_in_resource_key(request: &Value) -> Result<Value, String> {
    let url = op_text(request, "url");
    match url_normalize_resource(&url).and_then(|text| url_parse(&text)) {
        Some(parts) => {
            let path = parts.pathname.trim_end_matches('/');
            string_result(format!("{}{}", url_origin(&parts), path))
        }
        None => Ok(Value::Null),
    }
}

fn op_built_in_mcp_clients(request: &Value) -> Result<Value, String> {
    let resource = op_text(request, "resource");
    let key = url_normalize_resource(&resource).and_then(|text| url_parse(&text)).map(|parts| {
        format!("{}{}", url_origin(&parts), parts.pathname.trim_end_matches('/'))
    });
    let Some(key) = key else {
        return Ok(Value::Array(Vec::new()));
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
    Ok(Value::Array(matched))
}

fn pi_client_resource(record: &Map<String, Value>) -> String {
    record.get("resource").and_then(Value::as_str).unwrap_or("").to_string()
}

fn op_built_in_mcp_client(request: &Value) -> Result<Value, String> {
    let Some(issuer) = op_opt_text(request, "issuer") else {
        return Ok(Value::Null);
    };
    let clients = request.get("clients").and_then(Value::as_array).cloned().unwrap_or_default();
    let found = clients.iter().find(|client| {
        client
            .as_object()
            .is_some_and(|record| issuers_match(&op_text_map(record, "issuer"), &issuer))
    });
    match found {
        Some(client) => Ok(client.clone()),
        None => Ok(Value::Null),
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

fn op_built_in_mcp_clients_default(request: &Value) -> Result<Value, String> {
    let resource = op_text(request, "resource");
    let Some(key) = resource_key(&resource) else {
        return Ok(Value::Array(Vec::new()));
    };
    let matched: Vec<Value> = built_in_clients_value()
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|client| {
            let Some(record) = client.as_object() else {
                return false;
            };
            resource_key(&pi_client_resource(record)).as_deref() == Some(key.as_str())
        })
        .collect();
    Ok(Value::Array(matched))
}
fn op_built_in_mcp_client_default(request: &Value) -> Result<Value, String> {
    let Some(issuer) = op_opt_text(request, "issuer") else {
        return Ok(Value::Null);
    };
    let resource = op_text(request, "resource");
    match built_in_client_tuple(&resource, Some(&issuer)) {
        Some((resource, issuer, client_id, redirect_url)) => {
            let value = json!({
                "resource": resource,
                "issuer": issuer,
                "clientId": client_id,
                "redirectUrl": redirect_url,
            });
            Ok(value)
        }
        None => Ok(Value::Null),
    }
}
fn op_sign_in_app_redirect_url_default(request: &Value) -> Result<Value, String> {
    let resource = op_text(request, "resource");
    let own = op_text(request, "own");
    string_result(sign_in_app_redirect_url_for(&resource, &own))
}

fn op_refresh_can_pass(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let pass = !op_bool_map(&f, "isOAuthError")
        || op_bool_map(&f, "isServerError")
        || op_bool_map(&f, "isTemporarilyUnavailable")
        || op_bool_map(&f, "isTooManyRequests");
    bool_result(pass)
}

fn mo_op_keep_non_null(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for entry in entries {
            if entry.get("value").is_some_and(Value::is_null) {
                continue;
            }
            out.push(Value::Array(vec![
                Value::String(entry.get("key").and_then(Value::as_str).unwrap_or("").to_string()),
                entry.get("value").cloned().unwrap_or(Value::Null),
            ]));
        }
    }
    Ok(Value::Array(out))
}

fn mo_op_client_information(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let starred = |action: &str, client: Value| {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String(action.to_string()));
        out.insert("client".to_string(), client);
        Ok(Value::Object(out))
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

fn other_redirect_name(redirect_url: Option<&str>, first: &str, own: &str) -> Option<String> {
    let mut addresses: Vec<&str> = Vec::new();
    if !addresses.contains(&first) {
        addresses.push(first);
    }
    if !addresses.contains(&own) {
        addresses.push(own);
    }
    for address in addresses {
        let Some(localhost) = localhost_redirect_url(address) else {
            continue;
        };
        if redirect_url == Some(address) {
            return Some(localhost);
        }
        if redirect_url == Some(localhost.as_str()) {
            return Some(address.to_string());
        }
    }
    None
}
fn op_client_provider_setup(request: &Value) -> Result<Value, String> {
    let redirect_url = op_text(request, "redirectUrl");
    let first = op_text(request, "firstRedirectUrl");
    let localhost = localhost_redirect_url(&redirect_url);
    let first_localhost = localhost_redirect_url(&first);
    let unanswered = op_opt_text(request, "unansweredRedirectUrl");
    let deep_link_eligible = unanswered.as_deref().is_some_and(|text| {
        !text.is_empty()
            && (localhost.as_deref() == Some(text) || first_localhost.as_deref() == Some(text))
    });
    let retry = other_redirect_name(unanswered.as_deref(), &first, &redirect_url);
    let mut out = Map::new();
    out.insert(
        "localhostRedirectUrl".to_string(),
        localhost.map_or(Value::Null, Value::String),
    );
    out.insert(
        "deepLinkEligible".to_string(),
        Value::Bool(deep_link_eligible),
    );
    out.insert(
        "retryRedirectUrl".to_string(),
        retry.map_or(Value::Null, Value::String),
    );
    json_text_result(&Value::Object(out))
}
fn other_redirect_path(
    redirect_url: Option<&str>,
    own: &str,
    localhost: Option<&str>,
    first: &str,
) -> Option<String> {
    match redirect_url {
        Some(sent) if sent == own || localhost == Some(sent) => {
            callback_redirect_url(sent, MCP_OAUTH_CALLBACK_PATH)
        }
        _ => {
            let sent = redirect_url;
            let first_localhost = localhost_redirect_url(first);
            if first == own
                || sent.is_none()
                || sent == Some("")
                || (sent != Some(first) && sent != first_localhost.as_deref())
            {
                None
            } else {
                let sent = sent.unwrap_or("");
                match (url_parse(sent), url_parse(own)) {
                    (Some(mut parts), Some(own_parts)) => {
                        parts.pathname = own_parts.pathname;
                        Some(url_href(&parts))
                    }
                    _ => None,
                }
            }
        }
    }
}
fn op_client_provider_other_redirect_path(request: &Value) -> Result<Value, String> {
    let redirect_url = op_opt_text(request, "redirectUrl");
    let own = op_text(request, "ownRedirectUrl");
    let localhost = op_opt_text(request, "localhostRedirectUrl");
    let first = op_text(request, "firstRedirectUrl");
    nullable_text_result(other_redirect_path(
        redirect_url.as_deref(),
        &own,
        localhost.as_deref(),
        &first,
    ))
}
fn other_redirect_names_list(
    sent: Option<&str>,
    first: &str,
    own: &str,
    localhost: Option<&str>,
    deep_link: Option<&str>,
) -> Vec<String> {
    let Some(localhost) = localhost else {
        return Vec::new();
    };
    let deep_link = deep_link.filter(|text| !text.is_empty());
    let first_localhost = localhost_redirect_url(first);
    let first_names: Vec<Option<String>> = vec![Some(first.to_string()), first_localhost];
    let own_names: Vec<Option<String>> = if first == own {
        Vec::new()
    } else {
        vec![Some(own.to_string()), Some(localhost.to_string())]
    };
    let mut names: Vec<Option<String>> = Vec::new();
    if deep_link.is_some() && sent == deep_link {
        names.extend(first_names.iter().cloned());
        names.extend(own_names.iter().cloned());
    } else {
        names.push(other_redirect_name(sent, first, own));
    }
    if let Some(sent) = sent
        && !sent.is_empty()
        && first_names
            .iter()
            .any(|name| name.as_deref() == Some(sent))
    {
        names.extend(own_names.iter().cloned());
    }
    names.into_iter().flatten().collect()
}
fn op_client_provider_other_redirect_names(request: &Value) -> Result<Value, String> {
    let sent = op_opt_text(request, "sent");
    let first = op_text(request, "firstRedirectUrl");
    let own = op_text(request, "redirectUrl");
    let localhost = op_opt_text(request, "localhostRedirectUrl");
    let deep_link = op_opt_text(request, "deepLinkRedirectUrl");
    let out = other_redirect_names_list(
        sent.as_deref(),
        &first,
        &own,
        localhost.as_deref(),
        deep_link.as_deref(),
    );
    Ok(Value::Array(out.into_iter().map(Value::String).collect()))
}
fn op_client_provider_redirect_url(request: &Value) -> Result<Value, String> {
    if op_bool(request, "exchangingCode")
        && let Some(opened) = op_opt_text(request, "openedRedirectUrl").filter(|text| !text.is_empty())
    {
        return string_result(opened);
    }
    let record = record_object(request, "record");
    let resource = op_text(request, "resource");
    let active_issuer = op_opt_text(request, "activeIssuer");
    let own = op_text(request, "redirectUrl");
    if record.get("app").is_some_and(Value::is_object) {
        return string_result(sign_in_app_redirect_url_for(&resource, &own));
    }
    if let Some(built) = built_in_client_tuple(&resource, active_issuer.as_deref()) {
        return string_result(built.3.to_string());
    }
    let client = optional_record(request, "registeredClient")
        .or_else(|| record.get("client").filter(|value| !value.is_null()).cloned());
    let Some(client) = client.filter(Value::is_object) else {
        return string_result(own);
    };
    let redirect_uris = text_array(client.get("redirect_uris"));
    let deep_link = op_opt_text(request, "deepLinkRedirectUrl").filter(|text| !text.is_empty());
    if let Some(deep_link) = deep_link
        && redirect_uris.iter().any(|uri| uri == &deep_link)
    {
        return string_result(deep_link);
    }
    let localhost = op_opt_text(request, "localhostRedirectUrl").filter(|text| !text.is_empty());
    if let Some(localhost) = localhost.clone()
        && registers_address(&redirect_uris, &localhost)
    {
        return string_result(localhost);
    }
    if registers_address(&redirect_uris, &own) {
        return string_result(own);
    }
    for address in [Some(own.as_str()), localhost.as_deref()] {
        if let Some(address) = address.filter(|text| !text.is_empty())
            && let Some(callback) = callback_redirect_url(address, MCP_OAUTH_CALLBACK_PATH)
            && registers_address(&redirect_uris, &callback)
        {
            return string_result(callback);
        }
    }
    string_result(own)
}
fn op_client_provider_client_metadata(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let app = record.get("app").and_then(Value::as_object);
    let scope = if let Some(app) = app {
        app.get("scope")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    } else if op_bool(request, "hasDiscovery") && !op_bool(request, "hasResourceMetadata") {
        let joined = text_array(request.get("discoveryScopesSupported")).join(" ");
        if joined.is_empty() { None } else { Some(joined) }
    } else {
        None
    };
    let methods = text_array(request.get("methods"));
    let retry = op_opt_text(request, "retryRedirectUrl");
    let redirect = retry.unwrap_or_else(|| op_text(request, "firstRedirectUrl"));
    let mut out = Map::new();
    out.insert(
        "client_name".to_string(),
        Value::String(MCP_CLIENT_NAME.to_string()),
    );
    out.insert(
        "client_uri".to_string(),
        Value::String("https://openbot.run".to_string()),
    );
    out.insert(
        "logo_uri".to_string(),
        Value::String("https://openbot.run/icon-512x512.png".to_string()),
    );
    out.insert(
        "redirect_uris".to_string(),
        Value::Array(vec![Value::String(redirect)]),
    );
    out.insert("application_type".to_string(), Value::String("native".to_string()));
    out.insert(
        "grant_types".to_string(),
        Value::Array(vec![
            Value::String("authorization_code".to_string()),
            Value::String("refresh_token".to_string()),
        ]),
    );
    out.insert(
        "response_types".to_string(),
        Value::Array(vec![Value::String("code".to_string())]),
    );
    for (key, value) in token_endpoint_auth_method_value(&methods) {
        out.insert(key, value);
    }
    if let Some(scope) = scope {
        out.insert("scope".to_string(), Value::String(scope));
    }
    json_text_result(&Value::Object(out))
}
fn select_provider_tokens(
    tokens: Option<&Value>,
    legacy_issuer: Option<&str>,
    active_issuer: Option<&str>,
    has_state: bool,
    exchanging_code: bool,
) -> (Option<Value>, Option<Value>) {
    let Some(tokens) = tokens.filter(|value| value.is_object()) else {
        return (None, None);
    };
    let object = tokens.as_object().unwrap_or_else(|| unreachable!());
    let issuer_is_string = object.get("issuer").is_some_and(Value::is_string);
    let legacy_match = legacy_issuer.is_some_and(|text| !text.is_empty())
        && active_issuer.is_some_and(|text| !text.is_empty())
        && issuers_match(
            legacy_issuer.unwrap_or(""),
            active_issuer.unwrap_or(""),
        );
    let selected = if issuer_is_string || legacy_match {
        Some(tokens.clone())
    } else {
        None
    };
    let Some(selected) = selected else {
        return (None, None);
    };
    let returned = {
        let object = selected.as_object();
        let refresh_truthy = object
            .and_then(|map| map.get("refresh_token"))
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty());
        if !refresh_truthy || !has_state || exchanging_code {
            selected.clone()
        } else {
            let mut next = Map::new();
            if let Some(map) = object {
                for (key, value) in map {
                    if key != "refresh_token" {
                        next.insert(key.clone(), value.clone());
                    }
                }
            }
            Value::Object(next)
        }
    };
    (Some(selected), Some(returned))
}
fn op_client_provider_tokens(request: &Value) -> Result<Value, String> {
    let (selected, returned) = select_provider_tokens(
        request.get("tokens"),
        op_opt_text(request, "legacyIssuer").as_deref(),
        op_opt_text(request, "activeIssuer").as_deref(),
        op_bool(request, "hasState"),
        op_bool(request, "exchangingCode"),
    );
    let mut out = Map::new();
    out.insert("selected".to_string(), selected.unwrap_or(Value::Null));
    out.insert("returned".to_string(), returned.unwrap_or(Value::Null));
    json_text_result(&Value::Object(out))
}
fn op_client_provider_save_client_information(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let information = request
        .get("information")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let has_state = op_bool(request, "hasState");
    let exchanging = op_bool(request, "exchangingCode");
    let methods = text_array(request.get("methods"));
    let redirect_url = op_text(request, "redirectUrl");
    let app = record.get("app").and_then(Value::as_object).cloned();
    let mut out = Map::new();
    if let Some(app) = app {
        let info_issuer = information.get("issuer").and_then(Value::as_str);
        let info_client = information.get("client_id").and_then(Value::as_str);
        let app_issuer = app.get("issuer").and_then(Value::as_str);
        if app_issuer.is_none_or(|text| text.is_empty())
            && let Some(issuer) = info_issuer
            && info_client == app.get("clientId").and_then(Value::as_str)
        {
            let mut next_app = app;
            next_app.insert("issuer".to_string(), Value::String(issuer.to_string()));
            let mut part = Map::new();
            part.insert("app".to_string(), Value::Object(next_app));
            out.insert("part".to_string(), Value::Object(part));
            out.insert("registeredClient".to_string(), Value::Null);
            return json_text_result(&Value::Object(out));
        }
        out.insert("part".to_string(), Value::Null);
        out.insert("registeredClient".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let stored_client_id = record
        .get("client")
        .and_then(Value::as_object)
        .and_then(|client| client.get("client_id"))
        .and_then(Value::as_str);
    let info_client_id = information.get("client_id").and_then(Value::as_str);
    let client = if info_client_id == Some(MCP_CLIENT_METADATA_URL) {
        let mut map = information.clone();
        map.insert(
            "redirect_uris".to_string(),
            Value::Array(vec![Value::String(redirect_url)]),
        );
        map.insert(
            "token_endpoint_auth_method".to_string(),
            Value::String("none".to_string()),
        );
        map
    } else if info_client_id == stored_client_id {
        information
    } else {
        with_issued_secret_method_value(&information, &methods)
    };
    let tokens_present = record.get("tokens").is_some_and(|value| !value.is_null());
    if has_state && !exchanging && tokens_present {
        out.insert("part".to_string(), Value::Null);
        out.insert("registeredClient".to_string(), Value::Object(client));
    } else {
        let mut part = Map::new();
        part.insert("client".to_string(), Value::Object(client));
        out.insert("part".to_string(), Value::Object(part));
        out.insert("registeredClient".to_string(), Value::Null);
    }
    json_text_result(&Value::Object(out))
}
fn op_client_provider_save_part(request: &Value) -> Result<Value, String> {
    let mut next = record_object(request, "record");
    for (key, value) in record_object(request, "part") {
        next.insert(key, value);
    }
    if op_bool(request, "hasDiscoveryState") && !has_unbound_credentials_inner(&next) {
        let mut discovery = Map::new();
        if let Some(url) = op_opt_text(request, "discoveryAuthorizationServerUrl") {
            discovery.insert("authorizationServerUrl".to_string(), Value::String(url));
        }
        if let Some(resource) = op_opt_text(request, "discoveryResourceMetadataUrl") {
            discovery.insert("resourceMetadataUrl".to_string(), Value::String(resource));
        }
        next.insert("discovery".to_string(), Value::Object(discovery));
    }
    let mut out = Map::new();
    out.insert("record".to_string(), Value::Object(next));
    json_text_result(&Value::Object(out))
}
fn op_client_provider_save_tokens(request: &Value) -> Result<Value, String> {
    let mut record = record_object(request, "record");
    let tokens = request.get("tokens").cloned().unwrap_or(Value::Null);
    let registered = optional_record(request, "registeredClient");
    let authorized = optional_record(request, "authorizedClient");
    let client_id_of = |value: &Value| {
        value
            .as_object()
            .and_then(|map| map.get("client_id"))
            .cloned()
    };
    let record_client_id = record.get("client").and_then(client_id_of);
    let authorized_id = authorized.as_ref().and_then(client_id_of);
    let replaced = authorized.is_some() && record_client_id != authorized_id;
    let client = registered.or_else(|| if replaced { authorized } else { None });
    if let Some(client) = client {
        record.insert("client".to_string(), client);
    }
    record.insert("tokens".to_string(), tokens);
    record.insert(
        "obtainedAt".to_string(),
        Value::from(request.get("nowMs").and_then(Value::as_i64).unwrap_or(0)),
    );
    record.remove("lostAt");
    record.remove("renewalFailedAt");
    if op_bool(request, "exchangingCode") {
        record.remove("neededScope");
    }
    if op_bool(request, "hasDiscoveryState") && !has_unbound_credentials_inner(&record) {
        let mut discovery = Map::new();
        if let Some(url) = op_opt_text(request, "discoveryAuthorizationServerUrl") {
            discovery.insert("authorizationServerUrl".to_string(), Value::String(url));
        }
        if let Some(resource) = op_opt_text(request, "discoveryResourceMetadataUrl") {
            discovery.insert("resourceMetadataUrl".to_string(), Value::String(resource));
        }
        record.insert("discovery".to_string(), Value::Object(discovery));
    }
    let mut out = Map::new();
    out.insert("record".to_string(), Value::Object(record));
    json_text_result(&Value::Object(out))
}
fn op_client_provider_client_information(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let active_issuer = op_opt_text(request, "activeIssuer");
    let app_present = record.get("app").is_some_and(js_truthy);
    let app = record.get("app").and_then(Value::as_object);
    let app_issuer = app
        .and_then(|value| value.get("issuer"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let exchanging = op_bool(request, "exchangingCode");
    let resource = op_text(request, "resource");
    let redirect_url = op_text(request, "redirectUrl");
    let first_redirect_url = op_text(request, "firstRedirectUrl");
    let legacy_issuer = op_opt_text(request, "legacyIssuer");
    let registered = optional_record(request, "registeredClient");
    let authorized = if exchanging {
        optional_record(request, "authorizedClient")
    } else {
        None
    };
    let record_client = record
        .get("client")
        .filter(|value| !value.is_null())
        .cloned();
    let credential_client = match record_client {
        Some(client) => {
            let issuer_is_string = client
                .as_object()
                .and_then(|map| map.get("issuer"))
                .is_some_and(Value::is_string);
            let legacy_match = legacy_issuer.as_deref().is_some_and(|text| !text.is_empty())
                && active_issuer.as_deref().is_some_and(|text| !text.is_empty())
                && issuers_match(
                    legacy_issuer.as_deref().unwrap_or(""),
                    active_issuer.as_deref().unwrap_or(""),
                );
            if issuer_is_string || legacy_match {
                Some(client)
            } else {
                None
            }
        }
        None => None,
    };
    let client = registered.or(authorized).or(credential_client);
    let built_in = if app_present {
        None
    } else {
        built_in_client_tuple(&resource, active_issuer.as_deref()).map(
            |(_, issuer, client_id, redirect)| {
                json!({
                    "clientId": client_id,
                    "redirectUrl": redirect,
                    "issuer": issuer,
                })
            },
        )
    };
    let redirect_uris = client
        .as_ref()
        .map(|value| text_array(value.get("redirect_uris")))
        .unwrap_or_default();
    let retry = op_opt_text(request, "retryRedirectUrl");
    let retry_present = retry.as_deref().is_some_and(|text| !text.is_empty());
    let first_localhost = localhost_redirect_url(&first_redirect_url);
    let first_address_registered = client.as_ref().is_some_and(|_| {
        registers_address(&redirect_uris, &first_redirect_url)
            || first_localhost
                .as_deref()
                .is_some_and(|localhost| registers_address(&redirect_uris, localhost))
    });
    let app_field = if app_present {
        let app = app.cloned().unwrap_or_default();
        json!({
            "clientId": app.get("clientId").cloned().unwrap_or(Value::Null),
            "clientSecret": app.get("clientSecret").cloned().unwrap_or(Value::Null),
            "issuer": app.get("issuer").cloned().unwrap_or(Value::Null),
        })
    } else {
        Value::Null
    };
    let app_redirect_uri = if app_present {
        sign_in_app_redirect_url_for(&resource, &redirect_url)
    } else {
        String::new()
    };
    let issuers_match_flag = app_issuer.as_deref().is_some_and(|text| !text.is_empty())
        && active_issuer.as_deref().is_some_and(|text| !text.is_empty())
        && issuers_match(
            app_issuer.as_deref().unwrap_or(""),
            active_issuer.as_deref().unwrap_or(""),
        );
    let retry_registered = retry_present
        && client.is_some()
        && retry
            .as_deref()
            .is_some_and(|value| registers_address(&redirect_uris, value));
    let metadata_client = client
        .as_ref()
        .and_then(|value| value.get("client_id"))
        .and_then(Value::as_str)
        == Some(MCP_CLIENT_METADATA_URL);
    let mut fields = Map::new();
    fields.insert("hasApp".to_string(), Value::Bool(app_present));
    fields.insert(
        "issuer".to_string(),
        app_issuer.map_or(Value::Null, Value::String),
    );
    fields.insert(
        "activeIssuer".to_string(),
        active_issuer.clone().map_or(Value::Null, Value::String),
    );
    fields.insert("issuersMatch".to_string(), Value::Bool(issuers_match_flag));
    fields.insert(
        "appRefused".to_string(),
        Value::Bool(op_bool(request, "appRefused")),
    );
    fields.insert("app".to_string(), app_field);
    fields.insert(
        "appRedirectUri".to_string(),
        Value::String(app_redirect_uri),
    );
    fields.insert("builtIn".to_string(), built_in.unwrap_or(Value::Null));
    fields.insert("hasClient".to_string(), Value::Bool(client.is_some()));
    fields.insert("exchangingCode".to_string(), Value::Bool(exchanging));
    fields.insert(
        "hasState".to_string(),
        Value::Bool(op_bool(request, "hasState")),
    );
    fields.insert(
        "discoveryHasRegistration".to_string(),
        Value::Bool(op_bool(request, "discoveryHasRegistration")),
    );
    fields.insert("retryPresent".to_string(), Value::Bool(retry_present));
    fields.insert("metadataClient".to_string(), Value::Bool(metadata_client));
    fields.insert(
        "retryRegistered".to_string(),
        Value::Bool(retry_registered),
    );
    fields.insert(
        "openedElsewhere".to_string(),
        Value::Bool(first_redirect_url == redirect_url),
    );
    fields.insert(
        "neverSignedIn".to_string(),
        Value::Bool(
            record.get("tokens").is_none_or(Value::is_null) && !map_defined(&record, "lostAt"),
        ),
    );
    fields.insert(
        "firstAddressRegistered".to_string(),
        Value::Bool(first_address_registered),
    );
    fields.insert("client".to_string(), client.unwrap_or(Value::Null));
    let mut result = mo_op_client_information(&Value::Object(fields))?;
    if let Some(out) = result.as_object_mut() {
        let action = out
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let secret = match action.as_str() {
            "app" => record
                .get("app")
                .and_then(Value::as_object)
                .and_then(|app| app.get("clientSecret"))
                .and_then(Value::as_str)
                .map(str::to_string),
            "throw-client-refused" | "register" | "client" => record
                .get("client")
                .and_then(Value::as_object)
                .and_then(|client| client.get("client_secret"))
                .and_then(Value::as_str)
                .map(str::to_string),
            _ => None,
        };
        out.insert("secret".to_string(), secret.map_or(Value::Null, Value::String));
    }
    Ok(result)
}
fn op_client_provider_refresh_prepare(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let stored_tokens = record.get("tokens");
    let issuer = op_opt_text(request, "discoveryUrl").or_else(|| {
        stored_tokens
            .and_then(Value::as_object)
            .and_then(|tokens| tokens.get("issuer"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let mut out = Map::new();
    let Some(issuer) = issuer.filter(|text| !text.is_empty()) else {
        out.insert("outcome".to_string(), Value::String("unusable".to_string()));
        out.insert("issuer".to_string(), Value::Null);
        out.insert("selected".to_string(), Value::Null);
        out.insert("refreshToken".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    };
    let (selected, returned) = select_provider_tokens(
        stored_tokens,
        op_opt_text(request, "legacyIssuer").as_deref(),
        Some(&issuer),
        op_bool(request, "hasState"),
        op_bool(request, "exchangingCode"),
    );
    let refresh_token = returned
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("refresh_token"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let outcome = if refresh_token.is_none() {
        Some("kept")
    } else if returned
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("issuer"))
        .and_then(Value::as_str)
        .is_some_and(|token_issuer| !issuers_match(token_issuer, &issuer))
    {
        Some("unusable")
    } else {
        None
    };
    out.insert(
        "outcome".to_string(),
        outcome.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert("issuer".to_string(), Value::String(issuer));
    out.insert("selected".to_string(), selected.unwrap_or(Value::Null));
    out.insert(
        "refreshToken".to_string(),
        refresh_token.map_or(Value::Null, Value::String),
    );
    json_text_result(&Value::Object(out))
}
fn op_client_provider_refresh_failure(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let refresh_token = op_text(request, "refreshToken");
    let client_refused = op_bool(request, "isInvalidClient") || op_bool(request, "isUnauthorizedClient");
    let can_pass = !op_bool(request, "isOAuthError")
        || op_bool(request, "isServerError")
        || op_bool(request, "isTemporarilyUnavailable")
        || op_bool(request, "isTooManyRequests");
    let mut out = Map::new();
    if !client_refused && !op_bool(request, "isInvalidGrant") {
        out.insert(
            "outcome".to_string(),
            Value::String(if can_pass { "kept" } else { "unusable" }.to_string()),
        );
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let current_refresh = record
        .get("tokens")
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("refresh_token"))
        .and_then(Value::as_str);
    if current_refresh != Some(refresh_token.as_str()) {
        out.insert("outcome".to_string(), Value::String("kept".to_string()));
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let mut kept = Map::new();
    for (key, value) in &record {
        if !matches!(key.as_str(), "tokens" | "obtainedAt" | "renewalFailedAt" | "client") {
            kept.insert(key.clone(), value.clone());
        }
    }
    if let Some(registration) = record.get("client").filter(|value| !value.is_null())
        && !client_refused
    {
        kept.insert("client".to_string(), registration.clone());
    }
    kept.insert(
        "lostAt".to_string(),
        Value::from(request.get("nowMs").and_then(Value::as_i64).unwrap_or(0)),
    );
    out.insert("outcome".to_string(), Value::String("lost".to_string()));
    out.insert("record".to_string(), Value::Object(kept));
    json_text_result(&Value::Object(out))
}
fn op_client_provider_discovery_from_stored(request: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    let discovery = match optional_record(request, "stored") {
        Some(stored) => {
            let stored = stored.as_object().cloned().unwrap_or_default();
            let mut map = Map::new();
            map.insert(
                "authorizationServerUrl".to_string(),
                stored
                    .get("authorizationServerUrl")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            if let Some(resource_metadata) = map_truthy_text(&stored, "resourceMetadataUrl") {
                map.insert(
                    "resourceMetadataUrl".to_string(),
                    Value::String(resource_metadata),
                );
            }
            Value::Object(map)
        }
        None => Value::Null,
    };
    out.insert("discovery".to_string(), discovery);
    json_text_result(&Value::Object(out))
}
fn op_client_provider_save_discovery(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let server_url = op_text(request, "authorizationServerUrl");
    let has_metadata = op_bool(request, "hasMetadata");
    let registration_endpoint = op_opt_text(request, "registrationEndpoint");
    let set_client_metadata_url = has_metadata
        && registration_endpoint
            .as_deref()
            .is_none_or(|text| text.is_empty());
    let skip = op_bool(request, "hasUnboundCredentials")
        && (op_opt_text(request, "legacyIssuer")
            .as_deref()
            .is_none_or(|text| text.is_empty())
            || !issuers_match(
                op_opt_text(request, "legacyIssuer").as_deref().unwrap_or(""),
                &server_url,
            ));
    let mut out = Map::new();
    out.insert(
        "setClientMetadataUrl".to_string(),
        Value::Bool(set_client_metadata_url),
    );
    if skip {
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let mut discovery = Map::new();
    discovery.insert(
        "authorizationServerUrl".to_string(),
        Value::String(server_url),
    );
    if let Some(resource_metadata) = op_opt_text(request, "resourceMetadataUrl") {
        discovery.insert(
            "resourceMetadataUrl".to_string(),
            Value::String(resource_metadata),
        );
    }
    let mut next = record;
    next.insert("discovery".to_string(), Value::Object(discovery));
    out.insert("record".to_string(), Value::Object(next));
    json_text_result(&Value::Object(out))
}
fn op_client_provider_invalidate_credentials(request: &Value) -> Result<Value, String> {
    let scope = op_text(request, "scope");
    let record = record_object(request, "record");
    let exchanging = op_bool(request, "exchangingCode");
    let mut out = Map::new();
    let mut clear_code_verifier = false;
    let mut clear_discovery = false;
    let mut clear_active_issuer = false;
    let mut clear_clients = false;
    let mut set_app_refused = false;
    let mut clear_storage = false;
    let mut next_record = Value::Null;
    if scope == "verifier" {
        clear_code_verifier = true;
    } else if scope == "discovery" {
        clear_discovery = true;
        clear_active_issuer = true;
        let mut next = record.clone();
        next.remove("discovery");
        next_record = Value::Object(next);
    } else {
        clear_clients = scope != "tokens";
        set_app_refused = scope != "tokens" && exchanging && record.get("app").is_some_and(js_truthy);
        if scope == "all" {
            clear_code_verifier = true;
            if let Some(app) = record.get("app").filter(|value| js_truthy(value)) {
                let mut next = Map::new();
                next.insert("app".to_string(), app.clone());
                next_record = Value::Object(next);
            } else {
                clear_storage = true;
            }
        } else if scope == "client" {
            let mut next = Map::new();
            for (key, value) in &record {
                if !matches!(key.as_str(), "tokens" | "obtainedAt" | "renewalFailedAt" | "client") {
                    next.insert(key.clone(), value.clone());
                }
            }
            for key in ["tokens", "obtainedAt", "renewalFailedAt"] {
                if let Some(value) = record.get(key) {
                    next.insert(key.to_string(), value.clone());
                }
            }
            next_record = Value::Object(next);
        } else {
            let mut next = Map::new();
            for (key, value) in &record {
                if !matches!(key.as_str(), "tokens" | "obtainedAt" | "renewalFailedAt" | "client") {
                    next.insert(key.clone(), value.clone());
                }
            }
            if let Some(client) = record.get("client") {
                next.insert("client".to_string(), client.clone());
            }
            next_record = Value::Object(next);
        }
    }
    out.insert(
        "clearCodeVerifier".to_string(),
        Value::Bool(clear_code_verifier),
    );
    out.insert("clearDiscovery".to_string(), Value::Bool(clear_discovery));
    out.insert(
        "clearActiveIssuer".to_string(),
        Value::Bool(clear_active_issuer),
    );
    out.insert("clearClients".to_string(), Value::Bool(clear_clients));
    out.insert("setAppRefused".to_string(), Value::Bool(set_app_refused));
    out.insert("clearStorage".to_string(), Value::Bool(clear_storage));
    out.insert("record".to_string(), next_record);
    json_text_result(&Value::Object(out))
}
fn op_client_provider_other_address(request: &Value) -> Result<Value, String> {
    let resource = op_text(request, "resourceHref");
    let requested_href = op_text(request, "requestedHref");
    let Some(mut address) = url_parse(&resource) else {
        return nullable_text_result(None);
    };
    if address.scheme != "https" {
        return nullable_text_result(None);
    }
    let Some(requested) = url_parse(&requested_href) else {
        return nullable_text_result(None);
    };
    let base = if address.pathname.ends_with('/') {
        address.pathname.clone()
    } else {
        format!("{}/", address.pathname)
    };
    if requested.pathname.starts_with(&base) {
        address.pathname = requested.pathname;
    }
    address.search = String::new();
    address.hash = String::new();
    nullable_text_result(Some(url_href(&address)))
}
fn op_client_provider_registration_url(request: &Value) -> Result<Value, String> {
    if !op_bool(request, "hasDiscovery") {
        return nullable_text_result(None);
    }
    let endpoint = if op_bool(request, "hasMetadata") {
        op_opt_text(request, "registrationEndpoint")
    } else {
        let server_url = op_text(request, "authorizationServerUrl");
        url_parse(&server_url).map(|mut parts| {
            parts.pathname = "/register".to_string();
            parts.search = String::new();
            parts.hash = String::new();
            url_href(&parts)
        })
    };
    let Some(endpoint) = endpoint.filter(|text| !text.is_empty()) else {
        return nullable_text_result(None);
    };
    match url_parse(&endpoint) {
        Some(parts) => nullable_text_result(Some(url_href(&parts))),
        None => nullable_text_result(None),
    }
}
fn op_client_provider_authorization_url(request: &Value) -> Result<Value, String> {
    let url = op_text(request, "url");
    let app_scope = op_opt_text(request, "appScope").filter(|text| !text.is_empty());
    let supported = text_array(request.get("scopesSupported"));
    let needed = op_opt_text(request, "neededScope");
    let granted = op_opt_text(request, "grantedScope");
    let server_prompt = with_server_prompt_url(&url);
    let scoped = if let Some(app_scope) = app_scope.as_deref() {
        with_app_scope_url(&server_prompt, Some(app_scope))
    } else {
        with_offline_access_url(&server_prompt, &supported)
    };
    let with_needed = with_needed_scope_url(&scoped, needed.as_deref(), granted.as_deref());
    let final_url = with_google_offline_access_url(&with_needed);
    let parts = url_parse(&final_url);
    let params = parts
        .as_ref()
        .map(|parts| url_params(&parts.search))
        .unwrap_or_default();
    let client_id = url_params_get(&params, "client_id").map(str::to_string);
    let redirect_uri = url_params_get(&params, "redirect_uri").map(str::to_string);
    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(final_url));
    out.insert(
        "clientId".to_string(),
        client_id.map_or(Value::Null, Value::String),
    );
    out.insert(
        "redirectUri".to_string(),
        redirect_uri.map_or(Value::Null, Value::String),
    );
    json_text_result(&Value::Object(out))
}
fn op_metadata_status_acceptable(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_i64);
    let acceptable = match status {
        Some(status) => status < 500 && status != 408 && status != 429,
        None => false,
    };
    bool_result(acceptable)
}
fn op_authorization_server_choice(request: &Value) -> Result<Value, String> {
    let lookup = op_text(request, "lookup");
    let has_metadata = op_bool(request, "hasMetadata");
    let first = op_opt_text(request, "firstAuthorizationServer");
    let resource = op_text(request, "resource");
    let metadata = op_text(request, "metadataResource");
    let mut issuer = Value::Null;
    let mut discover_origin = Value::Null;
    if lookup == "this-server" {
        if has_metadata && names_this_server_match(&metadata, &resource) {
            issuer = first.map_or(Value::Null, Value::String);
        }
    } else if has_metadata {
        issuer = first.map_or(Value::Null, Value::String);
    } else if let Some(mut parts) = url_parse(&resource) {
        parts.pathname = "/".to_string();
        parts.search = String::new();
        parts.hash = String::new();
        discover_origin = Value::String(url_href(&parts));
    }
    let mut out = Map::new();
    out.insert("issuer".to_string(), issuer);
    out.insert("discoverOrigin".to_string(), discover_origin);
    json_text_result(&Value::Object(out))
}
fn normalize_url_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    let mut trailing_slash = path.ends_with('/');
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." {
            if segment == "." {
                trailing_slash = true;
            }
            continue;
        }
        if segment == ".." {
            segments.pop();
            trailing_slash = true;
            continue;
        }
        segments.push(segment);
        trailing_slash = false;
    }
    if segments.is_empty() {
        "/".to_string()
    } else if trailing_slash {
        format!("/{}/", segments.join("/"))
    } else {
        format!("/{}", segments.join("/"))
    }
}
fn names_this_server_match(metadata: &str, resource: &str) -> bool {
    let Some(configured) = url_parse(metadata) else {
        return false;
    };
    let Some(mut requested) = url_parse(resource) else {
        return false;
    };
    requested.hash = String::new();
    let configured_path = normalize_url_path(&configured.pathname);
    let requested_path = normalize_url_path(&requested.pathname);
    if url_origin(&requested) != url_origin(&configured)
        || requested_path.len() < configured_path.len()
    {
        return false;
    }
    let requested_dir = if requested_path.ends_with('/') {
        requested_path
    } else {
        format!("{requested_path}/")
    };
    let configured_dir = if configured_path.ends_with('/') {
        configured_path
    } else {
        format!("{configured_path}/")
    };
    requested_dir.starts_with(&configured_dir)
}
fn op_url_query_param(request: &Value) -> Result<Value, String> {
    let url_text = op_text(request, "url");
    let name = op_text(request, "name");
    let value = url_parse(&url_text).and_then(|parts| {
        url_params_get(&url_params(&parts.search), &name).map(str::to_string)
    });
    nullable_text_result(value)
}
fn op_query_param(request: &Value) -> Result<Value, String> {
    let query = op_text(request, "query");
    let name = op_text(request, "name");
    let value = url_params_get(&url_params(&query), &name).map(str::to_string);
    nullable_text_result(value)
}
fn op_readable_answer_inspect(request: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    if !op_bool(request, "ok") {
        out.insert("inspect".to_string(), Value::Bool(false));
        out.insert("metadata".to_string(), Value::Bool(false));
        return json_text_result(&Value::Object(out));
    }
    let method = op_opt_text(request, "method").unwrap_or_else(|| "GET".to_string());
    let pathname = op_text(request, "pathname");
    let content_type = op_opt_text(request, "contentType").unwrap_or_default();
    let metadata = method.to_uppercase() == "GET" && pathname.contains("/.well-known/");
    let page = content_type.contains("text/html");
    out.insert("inspect".to_string(), Value::Bool(metadata || page));
    out.insert("metadata".to_string(), Value::Bool(metadata));
    json_text_result(&Value::Object(out))
}
fn op_readable_answer_body(request: &Value) -> Result<Value, String> {
    let metadata = op_bool(request, "metadata");
    let body = op_text(request, "body");
    let action = if is_json_object_text(&body) {
        "return"
    } else if metadata {
        "notFound"
    } else if body.trim().is_empty() {
        "return"
    } else {
        "fail"
    };
    string_result(action.to_string())
}
fn is_json_object_text(body: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|value| value.is_object())
}
fn select_client_auth_method(client: &Map<String, Value>, supported: &[String]) -> String {
    let has_secret = client.contains_key("client_secret");
    let registered = client
        .get("token_endpoint_auth_method")
        .and_then(Value::as_str)
        .filter(|method| {
            !method.is_empty()
                && matches!(
                    *method,
                    "client_secret_basic" | "client_secret_post" | "none"
                )
                && (supported.is_empty()
                    || supported.iter().any(|entry| entry == method))
        });
    if let Some(method) = registered {
        return method.to_string();
    }
    if supported.is_empty() {
        return if has_secret {
            "client_secret_basic".to_string()
        } else {
            "none".to_string()
        };
    }
    if has_secret && supported.iter().any(|entry| entry == "client_secret_basic") {
        return "client_secret_basic".to_string();
    }
    if has_secret && supported.iter().any(|entry| entry == "client_secret_post") {
        return "client_secret_post".to_string();
    }
    if supported.iter().any(|entry| entry == "none") {
        return "none".to_string();
    }
    if has_secret {
        "client_secret_post".to_string()
    } else {
        "none".to_string()
    }
}
fn op_revoke_token_auth(request: &Value) -> Result<Value, String> {
    let client = request
        .get("client")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let supported = text_array(request.get("supported"));
    let method = select_client_auth_method(&client, &supported);
    let client_id = client
        .get("client_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let secret = client
        .get("client_secret")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let mut out = Map::new();
    if method == "client_secret_basic" && secret.is_some() {
        out.insert(
            "basic".to_string(),
            Value::String(format!("{}:{}", client_id, secret.unwrap_or(""))),
        );
        out.insert("clientId".to_string(), Value::Null);
        out.insert("clientSecret".to_string(), Value::Null);
    } else {
        out.insert("basic".to_string(), Value::Null);
        out.insert("clientId".to_string(), Value::String(client_id));
        if method == "client_secret_post" && secret.is_some() {
            out.insert(
                "clientSecret".to_string(),
                Value::String(secret.unwrap_or("").to_string()),
            );
        } else {
            out.insert("clientSecret".to_string(), Value::Null);
        }
    }
    json_text_result(&Value::Object(out))
}
fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|num| num != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
fn expiring_soon_value(record: &Map<String, Value>, margin_ms: i64, now: i64) -> bool {
    let tokens = record.get("tokens").and_then(Value::as_object);
    let seconds = tokens
        .and_then(|tokens| tokens.get("expires_in"))
        .and_then(Value::as_i64);
    let obtained = record.get("obtainedAt").and_then(Value::as_i64);
    match (seconds, obtained) {
        (Some(seconds), Some(obtained)) => {
            obtained + seconds * 1000 - margin_ms <= now
        }
        _ => false,
    }
}
fn record_credential_issuer(record: &Map<String, Value>, tokens: &Map<String, Value>) -> Option<String> {
    let credential_issuer = tokens
        .get("issuer")
        .and_then(Value::as_str);
    let discovery_url = record
        .get("discovery")
        .and_then(Value::as_object)
        .and_then(|discovery| discovery.get("authorizationServerUrl"))
        .and_then(Value::as_str);
    credential_issuer_inner(credential_issuer, discovery_url)
}
fn op_oauth_record_presence(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let tokens_truthy = record.get("tokens").is_some_and(js_truthy);
    let needs_sign_in = if tokens_truthy {
        map_defined(&record, "neededScope") || map_defined(&record, "renewalFailedAt")
    } else {
        map_defined(&record, "lostAt") || map_defined(&record, "app")
    };
    let has_sign_in = record.contains_key("tokens")
        || record.contains_key("lostAt")
        || record.contains_key("app");
    let mut out = Map::new();
    out.insert("needsSignIn".to_string(), Value::Bool(needs_sign_in));
    out.insert("hasSignIn".to_string(), Value::Bool(has_sign_in));
    json_text_result(&Value::Object(out))
}
fn op_oauth_signed_in_check(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let tokens = record.get("tokens").and_then(Value::as_object);
    let signed_in = tokens.is_some_and(|tokens| {
        let refresh = tokens
            .get("refresh_token")
            .is_some_and(js_truthy);
        refresh
            || !expiring_soon_value(
                &record,
                0,
                request.get("nowMs").and_then(Value::as_i64).unwrap_or(0),
            )
    });
    bool_result(signed_in)
}
fn op_oauth_app_summary(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut out = Map::new();
    let app = record.get("app").filter(|value| js_truthy(value));
    let summary = match app {
        Some(app) => {
            let app = app.as_object().cloned().unwrap_or_default();
            let mut summary = Map::new();
            summary.insert(
                "clientId".to_string(),
                app.get("clientId").cloned().unwrap_or(Value::Null),
            );
            summary.insert(
                "secretSaved".to_string(),
                Value::Bool(app.contains_key("clientSecret")),
            );
            let scope = match app.get("scope") {
                Some(Value::String(text)) => text.clone(),
                _ => String::new(),
            };
            summary.insert("scope".to_string(), Value::String(scope));
            Value::Object(summary)
        }
        None => Value::Null,
    };
    out.insert("summary".to_string(), summary);
    json_text_result(&Value::Object(out))
}
fn op_oauth_save_sign_in_app(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let input = request
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let client_id = input
        .get("clientId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let scope = input
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let stored_app = record.get("app").and_then(Value::as_object).cloned();
    let stored_secret = stored_app
        .as_ref()
        .and_then(|app| app.get("clientSecret"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let chosen_secret = match input.get("clientSecret") {
        Some(Value::Null) => stored_secret.clone(),
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    let included_secret = chosen_secret.filter(|text| !text.is_empty());
    let mut app = Map::new();
    app.insert("clientId".to_string(), Value::String(client_id.clone()));
    if let Some(secret) = &included_secret {
        app.insert("clientSecret".to_string(), Value::String(secret.clone()));
    }
    if !scope.is_empty() {
        app.insert("scope".to_string(), Value::String(scope));
    }
    let same_client = stored_app.as_ref().is_some_and(|stored| {
        stored.get("clientId").and_then(Value::as_str) == Some(client_id.as_str())
            && stored.get("clientSecret") == app.get("clientSecret")
    });
    let app_secret = app.get("clientSecret").and_then(Value::as_str);
    let issuer = if same_client
        || (app_secret.is_some_and(|text| !text.is_empty())
            && stored_app
                .as_ref()
                .and_then(|stored| stored.get("clientSecret"))
                .and_then(Value::as_str)
                == app_secret)
    {
        stored_app
            .as_ref()
            .and_then(|stored| stored.get("issuer"))
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    } else {
        None
    };
    if let Some(issuer) = issuer {
        app.insert("issuer".to_string(), Value::String(issuer));
    }
    let mut out = Map::new();
    if same_client {
        let mut next = record;
        next.insert("app".to_string(), Value::Object(app));
        out.insert("invalidate".to_string(), Value::Bool(false));
        out.insert("replacedTokens".to_string(), Value::Bool(false));
        out.insert("record".to_string(), Value::Object(next));
    } else {
        let mut next = Map::new();
        next.insert("app".to_string(), Value::Object(app));
        if let Some(discovery) = record.get("discovery").filter(|value| js_truthy(value)) {
            next.insert("discovery".to_string(), discovery.clone());
        }
        out.insert("invalidate".to_string(), Value::Bool(true));
        out.insert(
            "replacedTokens".to_string(),
            Value::Bool(record.contains_key("tokens")),
        );
        out.insert("record".to_string(), Value::Object(next));
    }
    json_text_result(&Value::Object(out))
}
fn op_oauth_remove_sign_in_app(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut out = Map::new();
    if !record.get("app").is_some_and(js_truthy) {
        out.insert("removed".to_string(), Value::Bool(false));
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let mut next = Map::new();
    if let Some(discovery) = record.get("discovery").filter(|value| js_truthy(value)) {
        next.insert("discovery".to_string(), discovery.clone());
    }
    out.insert("removed".to_string(), Value::Bool(true));
    out.insert("record".to_string(), Value::Object(next));
    json_text_result(&Value::Object(out))
}
fn op_oauth_end(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let rejected = op_text(request, "rejected");
    let mut out = Map::new();
    let Some(tokens) = record.get("tokens").and_then(Value::as_object) else {
        out.insert("result".to_string(), Value::Null);
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    };
    let access = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_string);
    if access.as_deref() != Some(rejected.as_str()) {
        out.insert(
            "result".to_string(),
            access.map_or(Value::Null, Value::String),
        );
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let mut kept = Map::new();
    for (key, value) in &record {
        if !matches!(key.as_str(), "tokens" | "obtainedAt" | "renewalFailedAt") {
            kept.insert(key.clone(), value.clone());
        }
    }
    kept.insert(
        "lostAt".to_string(),
        Value::from(request.get("nowMs").and_then(Value::as_i64).unwrap_or(0)),
    );
    out.insert("result".to_string(), Value::Null);
    out.insert("record".to_string(), Value::Object(kept));
    json_text_result(&Value::Object(out))
}
fn op_oauth_renewal_failure(request: &Value) -> Result<Value, String> {
    let Some(mut record) = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
    else {
        let mut out = Map::new();
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    };
    let rejected = op_text(request, "rejected");
    let access = record
        .get("tokens")
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("access_token"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut out = Map::new();
    if access.as_deref() != Some(rejected.as_str()) || map_defined(&record, "renewalFailedAt") {
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    record.insert(
        "renewalFailedAt".to_string(),
        Value::from(request.get("nowMs").and_then(Value::as_i64).unwrap_or(0)),
    );
    out.insert("record".to_string(), Value::Object(record));
    json_text_result(&Value::Object(out))
}
fn op_oauth_scope_refusal(request: &Value) -> Result<Value, String> {
    let Some(mut record) = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
    else {
        let mut out = Map::new();
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    };
    let rejected = op_text(request, "rejected");
    let access = record
        .get("tokens")
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("access_token"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut out = Map::new();
    if access.as_deref() != Some(rejected.as_str()) {
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    let stored_needed = map_optional_text(&record, "neededScope");
    let scope = op_opt_text(request, "scope");
    let union = scope_union_values(&[stored_needed.clone(), scope]);
    let needed_scope = if union.encode_utf16().count() <= 1024 {
        union
    } else {
        stored_needed.clone().unwrap_or_default()
    };
    if stored_needed.as_deref() == Some(needed_scope.as_str()) {
        out.insert("record".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    record.insert("neededScope".to_string(), Value::String(needed_scope));
    out.insert("record".to_string(), Value::Object(record));
    json_text_result(&Value::Object(out))
}
fn op_oauth_revocation_client(request: &Value) -> Result<Value, String> {
    let record = record_object(request, "record");
    let tokens = record.get("tokens").and_then(Value::as_object);
    let issuer = tokens.and_then(|tokens| record_credential_issuer(&record, tokens));
    let app = record.get("app").and_then(Value::as_object);
    let client_value = record.get("client").filter(|value| !value.is_null());
    let client = revocation_client_inner(
        issuer.as_deref(),
        record.get("app").is_some_and(js_truthy),
        app.and_then(|value| value.get("issuer")).and_then(Value::as_str),
        app.and_then(|value| value.get("clientId"))
            .and_then(Value::as_str)
            .unwrap_or(""),
        app.and_then(|value| value.get("clientSecret")).and_then(Value::as_str),
        record
            .get("client")
            .and_then(Value::as_object)
            .and_then(|client| client.get("issuer"))
            .and_then(Value::as_str),
        client_value,
    );
    let mut out = Map::new();
    out.insert(
        "issuer".to_string(),
        issuer.map_or(Value::Null, Value::String),
    );
    out.insert("client".to_string(), client.unwrap_or(Value::Null));
    json_text_result(&Value::Object(out))
}
fn op_oauth_access_token_start(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut out = Map::new();
    let Some(tokens) = record.get("tokens").and_then(Value::as_object) else {
        out.insert("action".to_string(), Value::String("return".to_string()));
        out.insert("value".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    };
    let fallback = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_string);
    let refused = map_defined(&record, "renewalFailedAt");
    let now = request.get("nowMs").and_then(Value::as_i64).unwrap_or(0);
    if !refused && !expiring_soon_value(&record, 0, now) {
        out.insert("action".to_string(), Value::String("return".to_string()));
        out.insert(
            "value".to_string(),
            fallback.map_or(Value::Null, Value::String),
        );
        return json_text_result(&Value::Object(out));
    }
    if record_credential_issuer(&record, tokens).is_none() {
        out.insert("action".to_string(), Value::String("return".to_string()));
        out.insert(
            "value".to_string(),
            if refused {
                Value::Null
            } else {
                fallback.map_or(Value::Null, Value::String)
            },
        );
        return json_text_result(&Value::Object(out));
    }
    out.insert("action".to_string(), Value::String("refresh".to_string()));
    out.insert("value".to_string(), Value::Null);
    json_text_result(&Value::Object(out))
}
fn op_oauth_access_token_after(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let fallback = op_opt_text(request, "fallback");
    let value = record
        .get("tokens")
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("access_token"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let refused_now = map_defined(&record, "renewalFailedAt");
    if refused_now && value.as_deref() == fallback.as_deref() {
        return nullable_text_result(None);
    }
    nullable_text_result(value)
}
fn op_oauth_refresh_access_start(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let rejected = op_text(request, "rejected");
    let mut out = Map::new();
    let Some(tokens) = record.get("tokens").and_then(Value::as_object) else {
        out.insert("action".to_string(), Value::String("return".to_string()));
        out.insert("value".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    };
    let access = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_string);
    if access.as_deref() != Some(rejected.as_str()) {
        out.insert("action".to_string(), Value::String("return".to_string()));
        out.insert(
            "value".to_string(),
            access.map_or(Value::Null, Value::String),
        );
        return json_text_result(&Value::Object(out));
    }
    let has_refresh = tokens
        .get("refresh_token")
        .is_some_and(js_truthy);
    if !has_refresh || record_credential_issuer(&record, tokens).is_none() {
        out.insert("action".to_string(), Value::String("end".to_string()));
        out.insert("value".to_string(), Value::Null);
        return json_text_result(&Value::Object(out));
    }
    out.insert("action".to_string(), Value::String("refresh".to_string()));
    out.insert("value".to_string(), Value::Null);
    json_text_result(&Value::Object(out))
}
fn op_oauth_refresh_access_after(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let rejected = op_text(request, "rejected");
    let raw = record
        .get("tokens")
        .and_then(Value::as_object)
        .and_then(|tokens| tokens.get("access_token"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut out = Map::new();
    if raw.as_deref() == Some(rejected.as_str()) {
        out.insert("value".to_string(), Value::Null);
        out.insert("markRenewalFailure".to_string(), Value::Bool(true));
    } else {
        out.insert(
            "value".to_string(),
            raw.map_or(Value::Null, Value::String),
        );
        out.insert("markRenewalFailure".to_string(), Value::Bool(false));
    }
    json_text_result(&Value::Object(out))
}
fn op_oauth_sign_in_offer_client(request: &Value) -> Result<Value, String> {
    let record = optional_record(request, "record")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let issuer = op_text(request, "issuer");
    let offered = record.get("app").is_some_and(js_truthy)
        || record.get("client").and_then(Value::as_object).is_some_and(|client| {
            let issuer_value = client.get("issuer");
            !issuer_value.is_some_and(Value::is_string)
                || issuer_value
                    .and_then(Value::as_str)
                    .is_some_and(|text| issuers_match(text, &issuer))
        });
    string_result(if offered { "offered" } else { "check" }.to_string())
}
fn op_accepts_new_client(request: &Value) -> Result<Value, String> {
    let accepts = !op_bool(request, "hasMetadata")
        || op_bool(request, "hasRegistrationEndpoint")
        || op_bool(request, "documentSupported");
    bool_result(accepts)
}

#[derive(Default)]
struct UnansweredRedirect {
    url: String,
    opened_elsewhere: bool,
}

#[derive(Default)]
struct State {
    generations: HashMap<String, u64>,
    unanswered: HashMap<String, UnansweredRedirect>,
    opened_elsewhere: HashSet<String>,
    providers: HashMap<u64, ProviderState>,
    next_provider: u64,
}

static OAUTH_INSTANCES: LazyLock<Mutex<HashMap<u64, State>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static OAUTH_NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn oauth_states() -> &'static Mutex<HashMap<u64, State>> {
    &OAUTH_INSTANCES
}
fn with_oauth_state<T>(
    instance: u64,
    action: impl FnOnce(&mut State) -> T,
) -> Option<T> {
    let mut guard = match oauth_states().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.get_mut(&instance).map(action)
}
fn request_instance(request: &Value) -> Option<u64> {
    request.get("instance").and_then(Value::as_u64)
}
fn op_oauth_state_create(_request: &Value) -> Result<Value, String> {
    let id = OAUTH_NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut guard = match oauth_states().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.insert(id, State::default());
    number_result(id as i64)
}
fn op_oauth_state_drop(request: &Value) -> Result<Value, String> {
    if let Some(instance) = request_instance(request) {
        let mut guard = match oauth_states().lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.remove(&instance);
    }
    bool_result(true)
}
fn op_oauth_state_generation(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let key = op_text(request, "key");
    let generation = with_oauth_state(instance, |state| {
        state.generations.get(&key).copied().unwrap_or(0)
    })
    .ok_or_else(invalid)?;
    number_result(generation as i64)
}
fn op_oauth_state_invalidate(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let key = op_text(request, "key");
    let generation = with_oauth_state(instance, |state| {
        let next = state.generations.get(&key).copied().unwrap_or(0).saturating_add(1);
        state.generations.insert(key.clone(), next);
        state.unanswered.remove(&key);
        next
    })
    .ok_or_else(invalid)?;
    number_result(generation as i64)
}
fn op_oauth_state_current(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let key = op_text(request, "key");
    let generation = request.get("generation").and_then(Value::as_u64).unwrap_or(0);
    let current = with_oauth_state(instance, |state| {
        state.generations.get(&key).copied().unwrap_or(0) == generation
    })
    .ok_or_else(invalid)?;
    bool_result(current)
}
fn op_oauth_opened_elsewhere_add(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let state_token = op_text(request, "state");
    with_oauth_state(instance, |state| {
        state.opened_elsewhere.insert(state_token);
    })
    .ok_or_else(invalid)?;
    bool_result(true)
}
fn op_oauth_opened_elsewhere_has(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let state_token = op_text(request, "state");
    let found = with_oauth_state(instance, |state| {
        state.opened_elsewhere.contains(&state_token)
    })
    .ok_or_else(invalid)?;
    bool_result(found)
}
fn op_oauth_opened_elsewhere_delete(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let state_token = op_text(request, "state");
    with_oauth_state(instance, |state| {
        state.opened_elsewhere.remove(&state_token);
    })
    .ok_or_else(invalid)?;
    bool_result(true)
}
fn op_oauth_opened_elsewhere_clear(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    with_oauth_state(instance, |state| {
        state.opened_elsewhere.clear();
    })
    .ok_or_else(invalid)?;
    bool_result(true)
}
fn op_oauth_sign_in_unanswered(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let key = op_text(request, "key");
    let opened_elsewhere = op_bool(request, "openedElsewhere");
    let has_last_attempt = op_bool(request, "hasLastAttempt");
    let last_unanswered = op_opt_text(request, "lastUnanswered");
    let last_attempt_opened_elsewhere = op_bool(request, "lastAttemptOpenedElsewhere");
    let result = with_oauth_state(instance, |state| {
        let stored = state
            .unanswered
            .remove(&key)
            .map(|entry| (entry.url, entry.opened_elsewhere));
        let previous = if has_last_attempt {
            match last_unanswered.filter(|text| !text.is_empty()) {
                Some(url) => Some((url, last_attempt_opened_elsewhere)),
                None => stored,
            }
        } else {
            stored
        };
        previous.and_then(|(url, flag)| {
            if flag == opened_elsewhere {
                Some(url)
            } else {
                None
            }
        })
    })
    .ok_or_else(invalid)?;
    nullable_text_result(result)
}
fn op_oauth_unanswered_save(request: &Value) -> Result<Value, String> {
    let instance = request_instance(request).ok_or_else(invalid)?;
    let key = op_text(request, "key");
    let url = op_text(request, "url");
    let opened_elsewhere = op_bool(request, "openedElsewhere");
    with_oauth_state(instance, |state| {
        state.unanswered.insert(
            key,
            UnansweredRedirect {
                url,
                opened_elsewhere,
            },
        );
    })
    .ok_or_else(invalid)?;
    bool_result(true)
}

fn registration_sent_address(body: &Map<String, Value>) -> Option<String> {
    let uris = body.get("redirect_uris")?.as_array()?;
    if uris.len() != 1 {
        return None;
    }
    uris[0].as_str().map(str::to_string)
}
fn registration_body_map(body: Option<String>) -> Option<Map<String, Value>> {
    let body = body?;
    let value: Value = serde_json::from_str(&body).ok()?;
    value.as_object().cloned()
}
fn registration_body_string(map: &Map<String, Value>) -> String {
    Value::Object(map.clone()).to_string()
}
fn op_registration_request(request: &Value) -> Result<Value, String> {
    let registration_url = op_opt_text(request, "registrationUrl");
    let is_post = op_opt_text(request, "method").as_deref() == Some("POST");
    let matches = is_post
        && registration_url.is_some_and(|url| {
            url_parse(&op_text(request, "inputHref"))
                .map(|parts| url_href(&parts) == url)
                .unwrap_or(false)
        });
    bool_result(matches)
}
fn op_registration_refuses_deep_link(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_i64).unwrap_or(0);
    let deep_link = op_opt_text(request, "deepLink").filter(|text| !text.is_empty());
    let mut refused = false;
    if status == 400
        && let Some(deep_link) = deep_link
        && let Some(body) = op_opt_text(request, "body")
        && let Ok(value) = serde_json::from_str::<Value>(&body)
        && let Some(uris) = value
            .as_object()
            .and_then(|map| map.get("redirect_uris"))
            .and_then(Value::as_array)
    {
        refused = uris
            .iter()
            .any(|uri| uri.as_str() == Some(deep_link.as_str()));
    }
    bool_result(refused)
}
fn op_registration_document_replaces_refusal(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_i64).unwrap_or(0);
    let supported = text_array(request.get("methodsSupported"));
    let replaces = (status == 401 || status == 403)
        && op_bool(request, "documentSupported")
        && supported.iter().any(|method| method == "none");
    bool_result(replaces)
}
fn op_registration_offline_access_body(request: &Value) -> Result<Value, String> {
    let body_text = op_opt_text(request, "body");
    let supported = text_array(request.get("scopesSupported"));
    let mut out = Map::new();
    let mut updated_body = Value::Null;
    if let Some(mut map) = registration_body_map(body_text) {
        let scope = map.get("scope").and_then(Value::as_str);
        if let Some(scope) = scope_with_offline_access(scope, &supported) {
            map.insert("scope".to_string(), Value::String(scope));
            updated_body = Value::String(registration_body_string(&map));
        }
    }
    out.insert("body".to_string(), updated_body);
    json_text_result(&Value::Object(out))
}
fn op_client_provider_other_path_body(request: &Value) -> Result<Value, String> {
    let own = op_text(request, "ownRedirectUrl");
    let localhost = op_opt_text(request, "localhostRedirectUrl");
    let first = op_text(request, "firstRedirectUrl");
    let mut out = Map::new();
    let mut updated = Value::Null;
    if let Some(mut map) = registration_body_map(op_opt_text(request, "body")) {
        let sent = registration_sent_address(&map);
        if let Some(other) = other_redirect_path(
            sent.as_deref(),
            &own,
            localhost.as_deref(),
            &first,
        ) {
            map.insert(
                "redirect_uris".to_string(),
                Value::Array(vec![Value::String(other)]),
            );
            updated = Value::String(registration_body_string(&map));
        }
    }
    out.insert("body".to_string(), updated);
    json_text_result(&Value::Object(out))
}
fn op_client_provider_other_redirect_bodies(request: &Value) -> Result<Value, String> {
    let Some(mut map) = registration_body_map(op_opt_text(request, "body")) else {
        return Ok(Value::Array(Vec::new()));
    };
    let sent = registration_sent_address(&map);
    let first = op_text(request, "firstRedirectUrl");
    let own = op_text(request, "redirectUrl");
    let localhost = op_opt_text(request, "localhostRedirectUrl");
    let deep_link = op_opt_text(request, "deepLinkRedirectUrl");
    let names = other_redirect_names_list(
        sent.as_deref(),
        &first,
        &own,
        localhost.as_deref(),
        deep_link.as_deref(),
    );
    let mut bodies = Vec::new();
    for name in names {
        map.insert(
            "redirect_uris".to_string(),
            Value::Array(vec![Value::String(name)]),
        );
        bodies.push(Value::String(registration_body_string(&map)));
    }
    Ok(Value::Array(bodies))
}
fn op_registration_replaces_address(request: &Value) -> Result<Value, String> {
    let mut replaced = false;
    if let Some(sent) = registration_body_map(op_opt_text(request, "sentBody")) {
        let address = registration_sent_address(&sent).filter(|text| !text.is_empty());
        if let Some(address) = address
            && let Some(response_body) = op_opt_text(request, "responseBody")
            && let Ok(value) = serde_json::from_str::<Value>(&response_body)
            && let Some(client) = value.as_object()
            && let Some(uris) = client.get("redirect_uris").and_then(Value::as_array)
            && uris.iter().all(Value::is_string)
        {
            let registered: Vec<String> = uris
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            replaced = !registers_address(&registered, &address);
        }
    }
    bool_result(replaced)
}
fn op_registration_without_null_fields(request: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    let mut changed = false;
    let mut body = Value::Null;
    if let Some(reply) = op_opt_text(request, "replyBody")
        && let Ok(value) = serde_json::from_str::<Value>(&reply)
        && let Some(map) = value.as_object()
    {
        let filtered: Map<String, Value> = map
            .iter()
            .filter(|(_, value)| !value.is_null())
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if filtered.len() != map.len() {
            changed = true;
            body = Value::String(Value::Object(filtered).to_string());
        }
    }
    out.insert("changed".to_string(), Value::Bool(changed));
    out.insert("body".to_string(), body);
    json_text_result(&Value::Object(out))
}

struct ProviderState {
    resource: String,
    state_token: Option<String>,
    redirect_url: String,
    first_redirect_url: String,
    legacy_issuer: Option<String>,
    has_unbound_credentials: bool,
    localhost_redirect_url: Option<String>,
    deep_link_redirect_url: Option<String>,
    retry_redirect_url: Option<String>,
    code_verifier: Option<String>,
    secrets: IndexSet<String>,
    exchanging_code: bool,
    app_refused: bool,
    registered_client: Option<Value>,
    authorized_client: Option<Value>,
    active_issuer: Option<String>,
    discovery_state: Option<Value>,
    registration_pending: bool,
    registration_status: Option<i64>,
    redirect_refused: bool,
    opened_redirect_url: Option<String>,
    opened_url: Option<String>,
}

fn fields_value(fields: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in fields {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

fn optional_value(value: &Option<Value>) -> Value {
    value.clone().unwrap_or(Value::Null)
}

fn optional_text_value(value: &Option<String>) -> Value {
    value.clone().map_or(Value::Null, Value::String)
}

fn bool_field(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn handle_value(request: &Value) -> Result<u64, String> {
    request.get("handle").and_then(Value::as_u64).ok_or_else(invalid)
}

fn with_provider<T>(
    handle: u64,
    action: impl FnOnce(&mut ProviderState) -> Result<T, String>,
) -> Result<T, String> {
    let instance = handle >> 32;
    let provider_id = handle & 0xffff_ffff;
    let mut guard = match oauth_states().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let provider = state.providers.get_mut(&provider_id).ok_or_else(invalid)?;
    action(provider)
}

fn has_state_token(state_token: &Option<String>) -> bool {
    state_token.as_deref().is_some_and(|text| !text.is_empty())
}

fn add_provider_secret(provider: &mut ProviderState, value: Option<&str>) {
    if let Some(text) = value.filter(|text| !text.is_empty()) {
        provider.secrets.insert(text.to_string());
    }
}

fn add_token_secrets(provider: &mut ProviderState, tokens: &Value) {
    let Some(record) = tokens.as_object() else {
        return;
    };
    add_provider_secret(provider, record.get("access_token").and_then(Value::as_str));
    add_provider_secret(provider, record.get("refresh_token").and_then(Value::as_str));
}

fn legacy_issuer_from_record(record: &Map<String, Value>) -> Option<String> {
    let url = record
        .get("discovery")?
        .as_object()?
        .get("authorizationServerUrl")?
        .as_str()?;
    let parts = url_parse(url)?;
    if url_is_secure(&parts) {
        Some(url_href(&parts))
    } else {
        None
    }
}

fn load_provider_discovery(provider: &mut ProviderState, record: &Value) -> Result<Option<Value>, String> {
    if let Some(existing) = provider.discovery_state.clone() {
        provider.active_issuer = existing
            .get("authorizationServerUrl")
            .and_then(Value::as_str)
            .map(str::to_string);
        return Ok(Some(existing));
    }
    let stored_discovery = record.get("discovery").cloned().unwrap_or(Value::Null);
    let loaded = op_client_provider_discovery_from_stored(&fields_value(vec![
        ("stored", stored_discovery),
    ]))?;
    let discovery = loaded.get("discovery").cloned().unwrap_or(Value::Null);
    let option = if discovery.is_null() { None } else { Some(discovery) };
    provider.discovery_state = option.clone();
    provider.active_issuer = option
        .as_ref()
        .and_then(|value| value.get("authorizationServerUrl"))
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(option)
}

fn provider_client_matches(client: &Value, prepared_id: &Value) -> bool {
    client.as_object().and_then(|record| record.get("client_id")) == Some(prepared_id)
}

fn op_p_new(request: &Value) -> Result<Value, String> {
    let flow = request.get("flow").and_then(Value::as_u64).ok_or_else(invalid)?;
    let resource = op_text(request, "resource");
    let state_token = op_opt_text(request, "state");
    let redirect_url = op_text(request, "redirectUrl");
    let first_redirect_url = if bool_field(request, "open") {
        redirect_url.clone()
    } else {
        callback_redirect_url(&redirect_url, MCP_OAUTH_CALLBACK_PATH)
            .unwrap_or_else(|| redirect_url.clone())
    };
    let unanswered = op_opt_text(request, "unanswered");
    let stored = request.get("stored").cloned().unwrap_or(Value::Null);
    let stored_map = stored.as_object().cloned().unwrap_or_default();
    let localhost = localhost_redirect_url(&redirect_url);
    let first_localhost = localhost_redirect_url(&first_redirect_url);
    let deep_link_eligible = unanswered.as_deref().is_some_and(|text| {
        !text.is_empty() && (localhost.as_deref() == Some(text) || first_localhost.as_deref() == Some(text))
    });
    let retry = other_redirect_name(unanswered.as_deref(), &first_redirect_url, &redirect_url);
    let legacy_issuer = legacy_issuer_from_record(&stored_map);
    let has_unbound_credentials = has_unbound_credentials_inner(&stored_map);
    let mut guard = match oauth_states().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let state = guard.get_mut(&flow).ok_or_else(invalid)?;
    if flow >= (1u64 << 21) || state.next_provider >= u32::MAX as u64 {
        return Err("internal".to_string());
    }
    state.next_provider += 1;
    let provider_id = state.next_provider;
    state.providers.insert(
        provider_id,
        ProviderState {
            resource,
            state_token,
            redirect_url,
            first_redirect_url,
            legacy_issuer,
            has_unbound_credentials,
            localhost_redirect_url: localhost,
            deep_link_redirect_url: None,
            retry_redirect_url: retry,
            code_verifier: None,
            secrets: IndexSet::new(),
            exchanging_code: false,
            app_refused: false,
            registered_client: None,
            authorized_client: None,
            active_issuer: None,
            discovery_state: None,
            registration_pending: false,
            registration_status: None,
            redirect_refused: false,
            opened_redirect_url: None,
            opened_url: None,
        },
    );
    let handle = (flow << 32) | provider_id;
    Ok(Value::Array(vec![Value::from(handle), Value::Bool(deep_link_eligible)]))
}

fn op_p_drop(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    let instance = handle >> 32;
    let provider_id = handle & 0xffff_ffff;
    let mut guard = match oauth_states().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(state) = guard.get_mut(&instance) {
        state.providers.remove(&provider_id);
    }
    Ok(Value::Bool(true))
}

fn op_p_deep(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let deep = op_opt_text(request, "value");
        if deep.is_some() {
            provider.retry_redirect_url = deep.clone();
        }
        provider.deep_link_redirect_url = deep;
        Ok(Value::Null)
    })
}

fn op_p_redirect(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let request_value = fields_value(vec![
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
            ("openedRedirectUrl", optional_text_value(&provider.opened_redirect_url)),
            ("record", request.get("record").cloned().unwrap_or(Value::Null)),
            ("resource", Value::String(provider.resource.clone())),
            ("activeIssuer", optional_text_value(&provider.active_issuer)),
            ("redirectUrl", Value::String(provider.redirect_url.clone())),
            ("deepLinkRedirectUrl", optional_text_value(&provider.deep_link_redirect_url)),
            ("localhostRedirectUrl", optional_text_value(&provider.localhost_redirect_url)),
            ("registeredClient", optional_value(&provider.registered_client)),
        ]);
        op_client_provider_redirect_url(&request_value)
    })
}

fn op_p_meta(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let metadata = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"))
            .cloned();
        let methods = metadata
            .as_ref()
            .and_then(|value| value.get("token_endpoint_auth_methods_supported"))
            .cloned()
            .unwrap_or(Value::Null);
        let scopes = metadata
            .as_ref()
            .and_then(|value| value.get("scopes_supported"))
            .cloned()
            .unwrap_or(Value::Null);
        let has_discovery = provider.discovery_state.is_some();
        let has_resource_metadata = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("resourceMetadata"))
            .is_some_and(js_truthy);
        let request_value = fields_value(vec![
            ("record", request.get("record").cloned().unwrap_or(Value::Null)),
            ("methods", methods),
            ("hasDiscovery", Value::Bool(has_discovery)),
            ("hasResourceMetadata", Value::Bool(has_resource_metadata)),
            ("discoveryScopesSupported", scopes),
            ("retryRedirectUrl", optional_text_value(&provider.retry_redirect_url)),
            ("firstRedirectUrl", Value::String(provider.first_redirect_url.clone())),
        ]);
        op_client_provider_client_metadata(&request_value)
    })
}

fn op_p_info(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let metadata = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"));
        let discovery_has_registration = metadata
            .and_then(|value| value.get("registration_endpoint"))
            .is_some_and(js_truthy);
        let request_value = fields_value(vec![
            ("record", record),
            ("activeIssuer", optional_text_value(&provider.active_issuer)),
            ("appRefused", Value::Bool(provider.app_refused)),
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
            ("hasState", Value::Bool(has_state_token(&provider.state_token))),
            ("discoveryHasRegistration", Value::Bool(discovery_has_registration)),
            ("firstRedirectUrl", Value::String(provider.first_redirect_url.clone())),
            ("redirectUrl", Value::String(provider.redirect_url.clone())),
            ("resource", Value::String(provider.resource.clone())),
            ("legacyIssuer", optional_text_value(&provider.legacy_issuer)),
            ("registeredClient", optional_value(&provider.registered_client)),
            ("authorizedClient", optional_value(&provider.authorized_client)),
            ("retryRedirectUrl", optional_text_value(&provider.retry_redirect_url)),
        ]);
        let result = op_client_provider_client_information(&request_value)?;
        if let Some(secret) = result.get("secret").and_then(Value::as_str) {
            add_provider_secret(provider, Some(secret));
        }
        let action = result.get("action").and_then(Value::as_str).unwrap_or("");
        let (error, client) = match action {
            "throw-issuer" => (
                Value::String("error.backend.mcpSignInAppIssuerChanged".to_string()),
                Value::Null,
            ),
            "throw-refused" => (
                Value::String("error.backend.mcpSignInAppRefused".to_string()),
                Value::Null,
            ),
            "throw-client-refused" => (
                Value::String("error.backend.mcpSignInClientRefused".to_string()),
                Value::Null,
            ),
            "register" => {
                provider.registration_pending = true;
                (Value::Null, Value::Null)
            }
            _ => (
                Value::Null,
                result.get("client").cloned().unwrap_or(Value::Null),
            ),
        };
        Ok(Value::Array(vec![error, client]))
    })
}

fn op_p_tokens(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let tokens = record.get("tokens").cloned().unwrap_or(Value::Null);
        let request_value = fields_value(vec![
            ("tokens", tokens),
            ("legacyIssuer", optional_text_value(&provider.legacy_issuer)),
            ("activeIssuer", optional_text_value(&provider.active_issuer)),
            ("hasState", Value::Bool(has_state_token(&provider.state_token))),
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
        ]);
        let result = op_client_provider_tokens(&request_value)?;
        let selected = result.get("selected").cloned().unwrap_or(Value::Null);
        if !selected.is_null() {
            add_token_secrets(provider, &selected);
        }
        Ok(result.get("returned").cloned().unwrap_or(Value::Null))
    })
}

fn op_p_save_tokens(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let tokens = request.get("tokens").cloned().unwrap_or(Value::Null);
        add_token_secrets(provider, &tokens);
        let discovery = provider.discovery_state.clone();
        let request_value = fields_value(vec![
            ("record", record),
            ("tokens", tokens),
            ("registeredClient", optional_value(&provider.registered_client)),
            ("authorizedClient", optional_value(&provider.authorized_client)),
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
            ("nowMs", request.get("nowMs").cloned().unwrap_or(Value::from(0i64))),
            ("hasDiscoveryState", Value::Bool(discovery.is_some())),
            (
                "discoveryAuthorizationServerUrl",
                discovery
                    .as_ref()
                    .and_then(|value| value.get("authorizationServerUrl"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
            (
                "discoveryResourceMetadataUrl",
                discovery
                    .as_ref()
                    .and_then(|value| value.get("resourceMetadataUrl"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
        ]);
        let result = op_client_provider_save_tokens(&request_value)?;
        provider.registered_client = None;
        Ok(result.get("record").cloned().unwrap_or(Value::Null))
    })
}

fn op_p_save_info(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        provider.registration_pending = false;
        provider.registration_status = None;
        provider.redirect_refused = false;
        let information = request.get("information").cloned().unwrap_or(Value::Null);
        add_provider_secret(provider, information.get("client_secret").and_then(Value::as_str));
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let metadata = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"));
        let methods = metadata
            .and_then(|value| value.get("token_endpoint_auth_methods_supported"))
            .cloned()
            .unwrap_or(Value::Null);
        let request_value = fields_value(vec![
            ("record", record.clone()),
            ("information", information),
            ("hasState", Value::Bool(has_state_token(&provider.state_token))),
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
            ("methods", methods),
            ("redirectUrl", Value::String(provider.redirect_url.clone())),
        ]);
        let result = op_client_provider_save_client_information(&request_value)?;
        let registered = result.get("registeredClient").cloned().unwrap_or(Value::Null);
        if !registered.is_null() {
            provider.registered_client = Some(registered);
            return Ok(Value::Null);
        }
        let part = result.get("part").cloned().unwrap_or(Value::Null);
        if part.is_null() {
            return Ok(Value::Null);
        }
        let discovery = provider.discovery_state.clone();
        let part_request = fields_value(vec![
            ("record", record),
            ("part", part),
            ("hasDiscoveryState", Value::Bool(discovery.is_some())),
            (
                "discoveryAuthorizationServerUrl",
                discovery
                    .as_ref()
                    .and_then(|value| value.get("authorizationServerUrl"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
            (
                "discoveryResourceMetadataUrl",
                discovery
                    .as_ref()
                    .and_then(|value| value.get("resourceMetadataUrl"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
        ]);
        let saved = op_client_provider_save_part(&part_request)?;
        Ok(saved.get("record").cloned().unwrap_or(Value::Null))
    })
}

fn op_p_prep(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let discovery = load_provider_discovery(provider, &record)?;
        let discovery_url = discovery
            .as_ref()
            .and_then(|value| value.get("authorizationServerUrl"))
            .cloned()
            .unwrap_or(Value::Null);
        let request_value = fields_value(vec![
            ("record", record),
            ("discoveryUrl", discovery_url),
            ("legacyIssuer", optional_text_value(&provider.legacy_issuer)),
            ("hasState", Value::Bool(has_state_token(&provider.state_token))),
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
        ]);
        let result = op_client_provider_refresh_prepare(&request_value)?;
        let selected = result.get("selected").cloned().unwrap_or(Value::Null);
        if !selected.is_null() {
            add_token_secrets(provider, &selected);
        }
        let issuer = result.get("issuer").cloned().unwrap_or(Value::Null);
        if let Some(text) = issuer.as_str() {
            provider.active_issuer = Some(text.to_string());
        }
        let outcome = result.get("outcome").cloned().unwrap_or(Value::Null);
        let refresh_token = result.get("refreshToken").cloned().unwrap_or(Value::Null);
        let resource_metadata_url = discovery
            .as_ref()
            .and_then(|value| value.get("resourceMetadataUrl"))
            .cloned()
            .unwrap_or(Value::Null);
        Ok(Value::Array(vec![
            outcome,
            issuer,
            refresh_token,
            resource_metadata_url,
        ]))
    })
}

fn op_p_fail(request: &Value) -> Result<Value, String> {
    let request_value = fields_value(vec![
        ("record", request.get("record").cloned().unwrap_or(Value::Null)),
        ("refreshToken", request.get("refreshToken").cloned().unwrap_or(Value::Null)),
        ("isOAuthError", Value::Bool(bool_field(request, "isOAuthError"))),
        ("isServerError", Value::Bool(bool_field(request, "isServerError"))),
        (
            "isTemporarilyUnavailable",
            Value::Bool(bool_field(request, "isTemporarilyUnavailable")),
        ),
        ("isTooManyRequests", Value::Bool(bool_field(request, "isTooManyRequests"))),
        ("isInvalidClient", Value::Bool(bool_field(request, "isInvalidClient"))),
        ("isUnauthorizedClient", Value::Bool(bool_field(request, "isUnauthorizedClient"))),
        ("isInvalidGrant", Value::Bool(bool_field(request, "isInvalidGrant"))),
        ("nowMs", request.get("nowMs").cloned().unwrap_or(Value::from(0i64))),
    ]);
    let result = op_client_provider_refresh_failure(&request_value)?;
    Ok(Value::Array(vec![
        result.get("outcome").cloned().unwrap_or(Value::Null),
        result.get("record").cloned().unwrap_or(Value::Null),
    ]))
}

fn op_p_disc(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let discovery = load_provider_discovery(provider, &record)?;
        Ok(discovery.unwrap_or(Value::Null))
    })
}

fn op_p_save_disc(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let discovery = request.get("discovery").cloned().unwrap_or(Value::Null);
        if discovery.is_null() {
            provider.discovery_state = None;
            provider.active_issuer = None;
        } else {
            provider.active_issuer = discovery
                .get("authorizationServerUrl")
                .and_then(Value::as_str)
                .map(str::to_string);
            provider.discovery_state = Some(discovery.clone());
        }
        let metadata = discovery
            .get("authorizationServerMetadata")
            .cloned()
            .unwrap_or(Value::Null);
        let has_metadata = !metadata.is_null() && js_truthy(&metadata);
        let registration_endpoint = metadata
            .as_object()
            .and_then(|value| value.get("registration_endpoint"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let request_value = fields_value(vec![
            ("record", request.get("record").cloned().unwrap_or(Value::Null)),
            (
                "authorizationServerUrl",
                discovery.get("authorizationServerUrl").cloned().unwrap_or(Value::Null),
            ),
            (
                "resourceMetadataUrl",
                discovery.get("resourceMetadataUrl").cloned().unwrap_or(Value::Null),
            ),
            ("hasMetadata", Value::Bool(has_metadata)),
            (
                "registrationEndpoint",
                registration_endpoint.map_or(Value::Null, Value::String),
            ),
            (
                "hasUnboundCredentials",
                Value::Bool(provider.has_unbound_credentials),
            ),
            ("legacyIssuer", optional_text_value(&provider.legacy_issuer)),
        ]);
        let result = op_client_provider_save_discovery(&request_value)?;
        let set_client_metadata_url = result
            .get("setClientMetadataUrl")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let record = result.get("record").cloned().unwrap_or(Value::Null);
        Ok(Value::Array(vec![
            Value::Bool(set_client_metadata_url),
            record,
        ]))
    })
}

fn op_p_inv(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let request_value = fields_value(vec![
            ("scope", request.get("scope").cloned().unwrap_or(Value::Null)),
            ("record", request.get("record").cloned().unwrap_or(Value::Null)),
            ("exchangingCode", Value::Bool(provider.exchanging_code)),
        ]);
        let result = op_client_provider_invalidate_credentials(&request_value)?;
        if op_bool(&result, "clearCodeVerifier") {
            provider.code_verifier = None;
        }
        if op_bool(&result, "clearDiscovery") {
            provider.discovery_state = None;
        }
        if op_bool(&result, "clearActiveIssuer") {
            provider.active_issuer = None;
        }
        if op_bool(&result, "clearClients") {
            provider.registered_client = None;
            provider.authorized_client = None;
        }
        if op_bool(&result, "setAppRefused") {
            provider.app_refused = true;
        }
        let clear_storage = op_bool(&result, "clearStorage");
        let record = result.get("record").cloned().unwrap_or(Value::Null);
        Ok(Value::Array(vec![Value::Bool(clear_storage), record]))
    })
}

fn op_p_auth(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let record = request.get("record").cloned().unwrap_or(Value::Null);
        let url = request.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        if !has_state_token(&provider.state_token) {
            return Ok(Value::Array(vec![
                Value::String("error.backend.mcpSignInNoBrowser".to_string()),
                Value::Null,
                Value::Null,
            ]));
        }
        if !url_parse(&url).is_some_and(|parts| url_is_secure(&parts)) {
            return Ok(Value::Array(vec![
                Value::String("error.backend.mcpSignInNotWebPage".to_string()),
                Value::Null,
                Value::Null,
            ]));
        }
        let app_scope = record
            .get("app")
            .and_then(Value::as_object)
            .and_then(|value| value.get("scope"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let needed_scope = record
            .get("neededScope")
            .and_then(Value::as_str)
            .map(str::to_string);
        let granted_scope = record
            .get("tokens")
            .and_then(Value::as_object)
            .and_then(|value| value.get("scope"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let scopes = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"))
            .and_then(|value| value.get("scopes_supported"))
            .cloned()
            .unwrap_or(Value::Null);
        let request_value = fields_value(vec![
            ("url", Value::String(url)),
            (
                "appScope",
                app_scope.map_or(Value::Null, Value::String),
            ),
            ("scopesSupported", scopes),
            (
                "neededScope",
                needed_scope.map_or(Value::Null, Value::String),
            ),
            (
                "grantedScope",
                granted_scope.map_or(Value::Null, Value::String),
            ),
        ]);
        let prepared = op_client_provider_authorization_url(&request_value)?;
        let prepared_url = prepared
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let prepared_client_id = prepared.get("clientId").cloned().unwrap_or(Value::Null);
        let prepared_redirect = prepared.get("redirectUri").cloned().unwrap_or(Value::Null);
        let app_present = record.get("app").is_some_and(js_truthy);
        let authorized = if app_present {
            None
        } else {
            provider
                .registered_client
                .clone()
                .filter(|client| provider_client_matches(client, &prepared_client_id))
                .or_else(|| {
                    record
                        .get("client")
                        .filter(|client| provider_client_matches(client, &prepared_client_id))
                        .cloned()
                })
        };
        provider.authorized_client = authorized;
        provider.opened_url = Some(prepared_url.clone());
        let previous = provider.opened_redirect_url.clone();
        provider.opened_redirect_url = match &prepared_redirect {
            Value::String(text) => Some(text.clone()),
            _ => None,
        };
        Ok(Value::Array(vec![
            Value::Null,
            Value::String(prepared_url),
            optional_text_value(&previous),
        ]))
    })
}

fn op_p_restore(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        provider.opened_redirect_url = request
            .get("previous")
            .and_then(Value::as_str)
            .map(str::to_string);
        Ok(Value::Null)
    })
}

fn op_p_begin(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        provider.exchanging_code = true;
        Ok(Value::Null)
    })
}

fn op_p_secret(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        add_provider_secret(provider, request.get("value").and_then(Value::as_str));
        Ok(Value::Null)
    })
}

fn op_p_secrets(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(Value::Array(
            provider.secrets.iter().cloned().map(Value::String).collect(),
        ))
    })
}

fn op_p_code_v(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(optional_text_value(&provider.code_verifier))
    })
}

fn op_p_save_code(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let value = request.get("codeVerifier").and_then(Value::as_str);
        add_provider_secret(provider, value);
        provider.code_verifier = value.map(str::to_string);
        Ok(Value::Null)
    })
}

fn base64_encode(text: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut index = 0usize;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        let first = bytes[index] as u32;
        let second = if remaining > 1 { bytes[index + 1] as u32 } else { 0 };
        let third = if remaining > 2 { bytes[index + 2] as u32 } else { 0 };
        let triple = (first << 16) | (second << 8) | third;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        if remaining > 1 {
            out.push(TABLE[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if remaining > 2 {
            out.push(TABLE[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
    out
}

fn op_p_revoke_request(request: &Value) -> Result<Value, String> {
    let client = request
        .get("client")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let supported = text_array(request.get("supported"));
    let method = select_client_auth_method(&client, &supported);
    let token = op_text(request, "token");
    let hint = op_text(request, "hint");
    let client_id = client
        .get("client_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let secret = client
        .get("client_secret")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let mut parts = vec![
        format!("token={}", form_encode(&token)),
        format!("token_type_hint={}", form_encode(&hint)),
    ];
    let authorization = if method == "client_secret_basic" && secret.is_some() {
        let raw = format!("{}:{}", client_id, secret.unwrap_or(""));
        Value::String(format!("Basic {}", base64_encode(&raw)))
    } else {
        parts.push(format!("client_id={}", form_encode(&client_id)));
        if method == "client_secret_post"
            && let Some(secret) = secret
        {
            parts.push(format!("client_secret={}", form_encode(secret)));
        }
        Value::Null
    };
    Ok(Value::Array(vec![
        Value::String(parts.join("&")),
        authorization,
    ]))
}

fn op_p_opened_r(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(optional_text_value(&provider.opened_redirect_url))
    })
}

fn op_p_opened_u(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(optional_text_value(&provider.opened_url))
    })
}

fn op_p_reg_pend(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(Value::Bool(provider.registration_pending))
    })
}

fn op_p_reg_unsup(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let metadata = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"));
        let registration_endpoint = metadata
            .and_then(|value| value.as_object())
            .and_then(|value| value.get("registration_endpoint"));
        let unsupported = provider.registration_pending
            && metadata.is_some()
            && !registration_endpoint.is_some_and(js_truthy);
        Ok(Value::Bool(unsupported))
    })
}

fn op_p_sign_miss(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let missing = provider.registration_pending
            && provider.registration_status.is_some()
            && provider.discovery_state.as_ref().is_some_and(|discovery| {
                let auth_missing = !discovery
                    .get("authorizationServerMetadata")
                    .is_some_and(js_truthy);
                let resource_missing = !discovery.get("resourceMetadata").is_some_and(js_truthy);
                auth_missing && resource_missing
            });
        Ok(Value::Bool(missing))
    })
}

fn op_p_reg_code(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(provider
            .registration_status
            .map_or(Value::Null, |status| Value::from(status)))
    })
}

fn op_p_refused(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(Value::Bool(provider.redirect_refused))
    })
}

fn op_p_server_host(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        Ok(provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerUrl"))
            .and_then(Value::as_str)
            .map_or(Value::Null, |text| Value::String(text.to_string())))
    })
}

fn op_p_other_res(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let Some(text) = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("resourceMetadata"))
            .and_then(Value::as_object)
            .and_then(|value| value.get("resource"))
            .and_then(Value::as_str)
            .filter(|text| url_parse(text).is_some())
        else {
            return Ok(Value::Null);
        };
        Ok(Value::String(text.to_string()))
    })
}

fn op_p_reg_url(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let discovery = provider.discovery_state.as_ref();
        let metadata = discovery.and_then(|value| value.get("authorizationServerMetadata"));
        let has_discovery = discovery.is_some();
        let has_metadata = metadata.is_some_and(js_truthy);
        let server_url = discovery
            .and_then(|value| value.get("authorizationServerUrl"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let endpoint = metadata
            .and_then(Value::as_object)
            .and_then(|value| value.get("registration_endpoint"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let request_value = fields_value(vec![
            ("hasDiscovery", Value::Bool(has_discovery)),
            ("hasMetadata", Value::Bool(has_metadata)),
            ("authorizationServerUrl", server_url.map_or(Value::Null, Value::String)),
            ("registrationEndpoint", endpoint.map_or(Value::Null, Value::String)),
        ]);
        op_client_provider_registration_url(&request_value)
    })
}

fn op_p_reg_off(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let body = request.get("body").cloned().unwrap_or(Value::Null);
        let scopes = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"))
            .and_then(|value| value.get("scopes_supported"))
            .cloned()
            .unwrap_or(Value::Null);
        let offline = op_registration_offline_access_body(&fields_value(vec![
            ("body", body.clone()),
            ("scopesSupported", scopes),
        ]))?;
        let updated = offline.get("body").cloned().unwrap_or(Value::Null);
        let final_body = if updated
            .as_str()
            .is_some_and(|text| !text.is_empty())
        {
            updated.clone()
        } else {
            body.clone()
        };
        let retry = if provider.localhost_redirect_url.is_none() {
            Value::Array(Vec::new())
        } else {
            op_client_provider_other_redirect_bodies(&fields_value(vec![
                ("body", final_body),
                ("firstRedirectUrl", Value::String(provider.first_redirect_url.clone())),
                ("redirectUrl", Value::String(provider.redirect_url.clone())),
                ("localhostRedirectUrl", optional_text_value(&provider.localhost_redirect_url)),
                ("deepLinkRedirectUrl", optional_text_value(&provider.deep_link_redirect_url)),
            ]))?
        };
        Ok(Value::Array(vec![updated, retry]))
    })
}

fn op_p_reg_reds(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        if provider.localhost_redirect_url.is_none() {
            return Ok(Value::Array(Vec::new()));
        }
        let request_value = fields_value(vec![
            ("body", request.get("body").cloned().unwrap_or(Value::Null)),
            ("firstRedirectUrl", Value::String(provider.first_redirect_url.clone())),
            ("redirectUrl", Value::String(provider.redirect_url.clone())),
            ("localhostRedirectUrl", optional_text_value(&provider.localhost_redirect_url)),
            ("deepLinkRedirectUrl", optional_text_value(&provider.deep_link_redirect_url)),
        ]);
        op_client_provider_other_redirect_bodies(&request_value)
    })
}

fn op_p_reg_path(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let request_value = fields_value(vec![
            ("body", request.get("body").cloned().unwrap_or(Value::Null)),
            ("ownRedirectUrl", Value::String(provider.redirect_url.clone())),
            ("localhostRedirectUrl", optional_text_value(&provider.localhost_redirect_url)),
            ("firstRedirectUrl", Value::String(provider.first_redirect_url.clone())),
        ]);
        let result = op_client_provider_other_path_body(&request_value)?;
        Ok(result.get("body").cloned().unwrap_or(Value::Null))
    })
}

fn op_p_reg_refuse(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        let request_value = fields_value(vec![
            ("status", request.get("status").cloned().unwrap_or(Value::from(0i64))),
            ("deepLink", optional_text_value(&provider.deep_link_redirect_url)),
            ("body", request.get("body").cloned().unwrap_or(Value::Null)),
        ]);
        op_registration_refuses_deep_link(&request_value)
    })
}

fn op_p_reg_result(request: &Value) -> Result<Value, String> {
    let handle = handle_value(request)?;
    with_provider(handle, |provider| {
        provider.registration_status = request.get("status").and_then(Value::as_i64);
        let status = provider.registration_status.unwrap_or(0);
        let metadata = provider
            .discovery_state
            .as_ref()
            .and_then(|value| value.get("authorizationServerMetadata"));
        let document_supported = metadata
            .and_then(|value| value.get("client_id_metadata_document_supported"))
            == Some(&Value::Bool(true));
        let methods = metadata
            .and_then(|value| value.get("token_endpoint_auth_methods_supported"))
            .cloned()
            .unwrap_or(Value::Null);
        let supported = text_array(Some(&methods));
        let replaces = (status == 401 || status == 403)
            && document_supported
            && supported.iter().any(|method| method == "none");
        let error_code = op_opt_text(request, "errorCode");
        provider.redirect_refused = error_code.as_deref() == Some("invalid_redirect_uri");
        if replaces {
            provider.redirect_refused = false;
        }
        Ok(Value::Array(vec![
            Value::Bool(replaces),
            Value::String(provider.redirect_url.clone()),
        ]))
    })
}
const OPS: [&str; 102] = ["mcpOAuthAccountKey", "mcpOAuthServerUrl", "issuersMatch", "errorKind", "needsNewGrant", "callbackRedirectUrl", "oauthStateDrop", "oauthStateCreate", "describeUnusableRedirectUrl", "oauthAccessTokenStart", "oauthAccessTokenAfter", "oauthRefreshAccessStart", "oauthRefreshAccessAfter", "oauthRenewalFailure", "oauthScopeRefusal", "oauthEnd", "oauthOpenedElsewhereClear", "oauthSignInUnanswered", "oauthOpenedElsewhereAdd", "oauthUnansweredSave", "oauthOpenedElsewhereDelete", "oauthOpenedElsewhereHas", "urlQueryParam", "queryParam", "oauthSignedInCheck", "oauthRecordPresence", "oauthSignInOfferClient", "oauthRevocationClient", "revocationEndpoint", "oauthAppSummary", "oauthSaveSignInApp", "oauthRemoveSignInApp", "oauthStateInvalidate", "oauthStateGeneration", "oauthStateCurrent", "pNew", "pDeep", "pRedirect", "pMeta", "pInfo", "pOpR", "pOpU", "pRegPend", "pRegUnsup", "pSignMiss", "pOtherRes", "namesThisServer", "clientProviderOtherAddress", "pRegCode", "pRefused", "pServerHost", "pRegUrl", "registrationRequest", "pRegOff", "pRegReds", "pRegRefuse", "pRegResult", "pRegPath", "pBegin", "pSaveInfo", "pTokens", "pSaveTokens", "pPrep", "pFail", "pSecret", "pSecrets", "pAuth", "pRestore", "pSaveDisc", "pDisc", "pSaveCode", "pCodeV", "pInv", "normalizeResource", "metadataStatusAcceptable", "authorizationServerChoice", "acceptsNewClientDecision", "legacyIssuer", "hasUnboundCredentials", "credentialIssuer", "scopeUnion", "withOfflineAccess", "registrationReplacesAddress", "registrationWithoutNullFields", "registrationErrorCode", "localhostRedirectUrl", "registersAddress", "scopeWithOfflineAccess", "carriesCredential", "readableAnswerInspect", "readableAnswerBody", "withoutHash", "movesToOwnWwwHost", "isSecureEndpoint", "pRevokeReq", "withIssuedSecretMethod", "expiringSoon", "builtInResourceKey", "builtInMcpClientsDefault", "builtInMcpClientDefault", "signInAppRedirectUrlDefault", "pDrop"];

fn positional_value(request: &Value, keys: &[&str]) -> Value {
    let Some(args) = request.get("a").and_then(Value::as_array) else {
        return request.clone();
    };
    let mut out = request.as_object().cloned().unwrap_or_default();
    out.remove("a");
    for (index, key) in keys.iter().enumerate() {
        out.insert(
            (*key).to_string(),
            args.get(index).cloned().unwrap_or(Value::Null),
        );
    }
    Value::Object(out)
}



fn positional_keys(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "acceptsNewClientDecision" => Some(&["hasMetadata", "hasRegistrationEndpoint", "documentSupported"]),
        "authorizationServerChoice" => Some(&["lookup", "hasMetadata", "metadataResource", "resource", "firstAuthorizationServer"]),
        "builtInMcpClient" => Some(&["resource", "issuer", "clients"]),
        "builtInMcpClientDefault" => Some(&["resource", "issuer"]),
        "builtInMcpClients" => Some(&["resource", "clients"]),
        "builtInMcpClientsDefault" => Some(&["resource"]),
        "builtInResourceKey" => Some(&["url"]),
        "callbackRedirectUrl" => Some(&["redirectUrl", "callbackPath"]),
        "carriesCredential" => Some(&["hasBody", "hasAuthorization"]),
        "clientInformation" => Some(&["entries"]),
        "clientProviderAuthorizationUrl" => Some(&["url", "appScope", "scopesSupported", "neededScope", "grantedScope"]),
        "clientProviderClientInformation" => Some(&["record", "activeIssuer", "appRefused", "exchangingCode", "hasState", "discoveryHasRegistration", "firstRedirectUrl", "redirectUrl", "resource", "legacyIssuer", "registeredClient", "authorizedClient", "retryRedirectUrl"]),
        "clientProviderClientMetadata" => Some(&["record", "methods", "hasDiscovery", "hasResourceMetadata", "discoveryScopesSupported", "retryRedirectUrl", "firstRedirectUrl"]),
        "clientProviderDiscoveryFromStored" => Some(&["stored"]),
        "clientProviderInvalidateCredentials" => Some(&["scope", "record", "exchangingCode"]),
        "clientProviderOtherAddress" => Some(&["resourceHref", "requestedHref"]),
        "clientProviderOtherPathBody" => Some(&["body", "ownRedirectUrl", "localhostRedirectUrl", "firstRedirectUrl"]),
        "clientProviderOtherRedirectBodies" => Some(&["body", "firstRedirectUrl", "redirectUrl", "localhostRedirectUrl", "deepLinkRedirectUrl"]),
        "clientProviderOtherRedirectNames" => Some(&["sent", "firstRedirectUrl", "redirectUrl", "localhostRedirectUrl", "deepLinkRedirectUrl"]),
        "clientProviderOtherRedirectPath" => Some(&["redirectUrl", "ownRedirectUrl", "localhostRedirectUrl", "firstRedirectUrl"]),
        "clientProviderRedirectUrl" => Some(&["exchangingCode", "openedRedirectUrl", "record", "resource", "activeIssuer", "redirectUrl", "deepLinkRedirectUrl", "localhostRedirectUrl", "registeredClient"]),
        "clientProviderRefreshFailure" => Some(&["record", "refreshToken", "isOAuthError", "isServerError", "isTemporarilyUnavailable", "isTooManyRequests", "isInvalidClient", "isUnauthorizedClient", "isInvalidGrant", "nowMs"]),
        "clientProviderRefreshPrepare" => Some(&["record", "discoveryUrl", "legacyIssuer", "hasState", "exchangingCode"]),
        "clientProviderRegistrationUrl" => Some(&["hasDiscovery", "hasMetadata", "authorizationServerUrl", "registrationEndpoint"]),
        "clientProviderSaveClientInformation" => Some(&["record", "information", "hasState", "exchangingCode", "methods", "redirectUrl"]),
        "clientProviderSaveDiscovery" => Some(&["record", "authorizationServerUrl", "resourceMetadataUrl", "hasMetadata", "registrationEndpoint", "hasUnboundCredentials", "legacyIssuer"]),
        "clientProviderSavePart" => Some(&["record", "part", "hasDiscoveryState", "discoveryAuthorizationServerUrl", "discoveryResourceMetadataUrl"]),
        "clientProviderSaveTokens" => Some(&["record", "tokens", "registeredClient", "authorizedClient", "exchangingCode", "nowMs", "hasDiscoveryState", "discoveryAuthorizationServerUrl", "discoveryResourceMetadataUrl"]),
        "clientProviderSetup" => Some(&["redirectUrl", "firstRedirectUrl", "unansweredRedirectUrl"]),
        "clientProviderTokens" => Some(&["tokens", "legacyIssuer", "activeIssuer", "hasState", "exchangingCode"]),
        "credentialIssuer" => Some(&["credentialIssuer", "discoveryUrl"]),
        "describeUnusableRedirectUrl" => Some(&["redirectUrl"]),
        "errorKind" => Some(&["causeName"]),
        "expiringSoon" => Some(&["expiresIn", "obtainedAt", "marginMs", "nowMs"]),
        "hasUnboundCredentials" => Some(&["record"]),
        "isAuthorizationUrlSafe" => Some(&["url"]),
        "isJsonObject" => Some(&["body"]),
        "isLoopbackHttp" => Some(&["url"]),
        "isSecureEndpoint" => Some(&["url"]),
        "issuersMatch" => Some(&["left", "right"]),
        "legacyIssuer" => Some(&["discoveryUrl"]),
        "localhostRedirectUrl" => Some(&["redirectUrl"]),
        "mcpOAuthAccountKey" => Some(&["url", "fragment"]),
        "mcpOAuthServerUrl" => Some(&["key"]),
        "metadataStatusAcceptable" => Some(&["status"]),
        "movesToOwnWwwHost" => Some(&["from", "to", "status"]),
        "namesThisServer" => Some(&["metadataResource", "resource"]),
        "needsNewGrant" => Some(&["neededScopePresent", "renewalFailedAtPresent"]),
        "normalizeResource" => Some(&["url"]),
        "oauthAccessTokenAfter" => Some(&["record", "fallback"]),
        "oauthAccessTokenStart" => Some(&["record", "nowMs"]),
        "oauthAppSummary" => Some(&["record"]),
        "oauthEnd" => Some(&["record", "rejected", "nowMs"]),
        "oauthOpenedElsewhereAdd" => Some(&["instance", "state"]),
        "oauthOpenedElsewhereClear" => Some(&["instance"]),
        "oauthOpenedElsewhereDelete" => Some(&["instance", "state"]),
        "oauthOpenedElsewhereHas" => Some(&["instance", "state"]),
        "oauthRecordPresence" => Some(&["record"]),
        "oauthRefreshAccessAfter" => Some(&["record", "rejected"]),
        "oauthRefreshAccessStart" => Some(&["record", "rejected"]),
        "oauthRemoveSignInApp" => Some(&["record"]),
        "oauthRenewalFailure" => Some(&["record", "rejected", "nowMs"]),
        "oauthRevocationClient" => Some(&["record"]),
        "oauthSaveSignInApp" => Some(&["record", "input"]),
        "oauthScopeRefusal" => Some(&["record", "rejected", "scope"]),
        "oauthSignInOfferClient" => Some(&["record", "issuer"]),
        "oauthSignInUnanswered" => Some(&["instance", "key", "openedElsewhere", "hasLastAttempt", "lastUnanswered", "lastAttemptOpenedElsewhere"]),
        "oauthSignedInCheck" => Some(&["record", "nowMs"]),
        "oauthStateCreate" => Some(&[]),
        "oauthStateCurrent" => Some(&["instance", "key", "generation"]),
        "oauthStateDrop" => Some(&["instance"]),
        "oauthStateGeneration" => Some(&["instance", "key"]),
        "oauthStateInvalidate" => Some(&["instance", "key"]),
        "oauthUnansweredSave" => Some(&["instance", "key", "url", "openedElsewhere"]),
        "pAuth" => Some(&["handle", "record", "url"]),
        "pBegin" => Some(&["handle"]),
        "pCodeV" => Some(&["handle"]),
        "pDeep" => Some(&["handle", "value"]),
        "pDrop" => Some(&["handle"]),
        "pDisc" => Some(&["handle", "record"]),
        "pFail" => Some(&["record", "refreshToken", "isOAuthError", "isServerError", "isTemporarilyUnavailable", "isTooManyRequests", "isInvalidClient", "isUnauthorizedClient", "isInvalidGrant", "nowMs"]),
        "pInfo" => Some(&["handle", "record"]),
        "pInv" => Some(&["handle", "record", "scope"]),
        "pMeta" => Some(&["handle", "record"]),
        "pNew" => Some(&["flow", "resource", "state", "redirectUrl", "open", "unanswered", "stored"]),
        "pOpR" => Some(&["handle"]),
        "pOpU" => Some(&["handle"]),
        "pOtherRes" => Some(&["handle"]),
        "pPrep" => Some(&["handle", "record"]),
        "pRedirect" => Some(&["handle", "record"]),
        "pRefused" => Some(&["handle"]),
        "pRegCode" => Some(&["handle"]),
        "pRegOff" => Some(&["handle", "body"]),
        "pRegPath" => Some(&["handle", "body"]),
        "pRegPend" => Some(&["handle"]),
        "pRegReds" => Some(&["handle", "body"]),
        "pRegRefuse" => Some(&["handle", "status", "body"]),
        "pRegResult" => Some(&["handle", "status", "errorCode"]),
        "pRegUnsup" => Some(&["handle"]),
        "pRegUrl" => Some(&["handle"]),
        "pRestore" => Some(&["handle", "previous"]),
        "pRevokeReq" => Some(&["client", "supported", "token", "hint"]),
        "pSaveCode" => Some(&["handle", "codeVerifier"]),
        "pSaveDisc" => Some(&["handle", "record", "discovery"]),
        "pSaveInfo" => Some(&["handle", "record", "information"]),
        "pSaveTokens" => Some(&["handle", "record", "tokens", "nowMs"]),
        "pSecret" => Some(&["handle", "value"]),
        "pSecrets" => Some(&["handle"]),
        "pServerHost" => Some(&["handle"]),
        "pSignMiss" => Some(&["handle"]),
        "pTokens" => Some(&["handle", "record"]),
        "queryParam" => Some(&["query", "name"]),
        "readableAnswerBody" => Some(&["metadata", "body"]),
        "readableAnswerInspect" => Some(&["ok", "method", "pathname", "contentType"]),
        "refreshCanPass" => Some(&["isOAuthError", "isServerError", "isTemporarilyUnavailable", "isTooManyRequests"]),
        "registersAddress" => Some(&["registered", "address"]),
        "registrationDocumentReplacesRefusal" => Some(&["status", "documentSupported", "methodsSupported"]),
        "registrationErrorCode" => Some(&["status", "body"]),
        "registrationOfflineAccessBody" => Some(&["body", "scopesSupported"]),
        "registrationRefusesDeepLink" => Some(&["status", "deepLink", "body"]),
        "registrationReplacesAddress" => Some(&["sentBody", "responseBody"]),
        "registrationRequest" => Some(&["inputHref", "registrationUrl", "method"]),
        "registrationWithoutNullFields" => Some(&["replyBody"]),
        "revocationClient" => Some(&["issuer", "hasApp", "appIssuer", "appClientId", "appClientSecret", "hasClient", "clientIssuer", "client"]),
        "revocationEndpoint" => Some(&["metadata"]),
        "revokeTokenAuth" => Some(&["client", "supported"]),
        "scopeUnion" => Some(&["scopes"]),
        "scopeWithOfflineAccess" => Some(&["scope", "scopesSupported"]),
        "signInAppRedirectUrl" => Some(&["resource", "own", "clients"]),
        "signInAppRedirectUrlDefault" => Some(&["resource", "own"]),
        "tokenEndpointAuthMethod" => Some(&["methods"]),
        "urlQueryParam" => Some(&["url", "name"]),
        "withAppScope" => Some(&["url", "appScope"]),
        "withGoogleOfflineAccess" => Some(&["url"]),
        "withIssuedSecretMethod" => Some(&["information", "methods"]),
        "withNeededScope" => Some(&["url", "needed", "granted"]),
        "withOfflineAccess" => Some(&["url", "scopesSupported"]),
        "withServerPrompt" => Some(&["url"]),
        "withoutHash" => Some(&["url"]),
        "withoutNullFields" => Some(&["entries"]),
        _ => None,
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let raw = request.get("op").and_then(Value::as_str).unwrap_or("");
    let rest = raw.strip_prefix("mcpOAuthFlow.").ok_or_else(invalid)?;
    let name = match rest.parse::<usize>() {
        Ok(index) => OPS.get(index).copied().ok_or_else(invalid)?,
        Err(_) => rest,
    };
    let req = match positional_keys(name) {
        Some(keys) => positional_value(&request, keys),
        None => request.clone(),
    };
    let value = match name {

        "clientInformation" => mo_op_client_information(&req),
        "withoutNullFields" => mo_op_keep_non_null(&req),
        "normalizeResource" => op_normalize_resource(&req),
        "mcpOAuthAccountKey" => op_mcp_oauth_account_key(&req),
        "mcpOAuthServerUrl" => op_mcp_oauth_server_url(&req),
        "namesThisServer" => op_names_this_server(&req),
        "legacyIssuer" => op_legacy_issuer(&req),
        "hasUnboundCredentials" => op_has_unbound_credentials(&req),
        "credentialIssuer" => op_credential_issuer(&req),
        "issuersMatch" => op_issuers_match(&req),
        "describeUnusableRedirectUrl" => op_describe_unusable_redirect_url(&req),
        "withServerPrompt" => op_with_server_prompt(&req),
        "withAppScope" => op_with_app_scope(&req),
        "scopeUnion" => op_scope_union(&req),
        "withNeededScope" => op_with_needed_scope(&req),
        "withOfflineAccess" => op_with_offline_access(&req),
        "registrationErrorCode" => op_registration_error_code(&req),
        "localhostRedirectUrl" => op_localhost_redirect_url(&req),
        "isLoopbackHttp" => op_is_loopback_http(&req),
        "callbackRedirectUrl" => op_callback_redirect_url(&req),
        "registersAddress" => op_registers_address(&req),
        "scopeWithOfflineAccess" => op_scope_with_offline_access(&req),
        "withGoogleOfflineAccess" => op_with_google_offline_access(&req),
        "isAuthorizationUrlSafe" => op_is_authorization_url_safe(&req),
        "isJsonObject" => op_is_json_object(&req),
        "withoutHash" => op_without_hash(&req),
        "carriesCredential" => op_carries_credential(&req),
        "movesToOwnWwwHost" => op_moves_to_own_www_host(&req),
        "isSecureEndpoint" => op_is_secure_endpoint(&req),
        "revocationClient" => op_revocation_client(&req),
        "revocationEndpoint" => op_revocation_endpoint(&req),
        "tokenEndpointAuthMethod" => op_token_endpoint_auth_method(&req),
        "withIssuedSecretMethod" => op_with_issued_secret_method(&req),
        "errorKind" => op_error_kind(&req),
        "needsNewGrant" => op_needs_new_grant(&req),
        "expiringSoon" => op_expiring_soon(&req),
        "builtInResourceKey" => op_built_in_resource_key(&req),
        "builtInMcpClients" => op_built_in_mcp_clients(&req),
        "builtInMcpClient" => op_built_in_mcp_client(&req),
        "signInAppRedirectUrl" => op_sign_in_app_redirect_url(&req),
        "refreshCanPass" => op_refresh_can_pass(&req),
        "clientProviderSetup" => op_client_provider_setup(&req),
        "clientProviderOtherRedirectPath" => op_client_provider_other_redirect_path(&req),
        "clientProviderOtherRedirectNames" => op_client_provider_other_redirect_names(&req),
        "clientProviderRedirectUrl" => op_client_provider_redirect_url(&req),
        "clientProviderClientMetadata" => op_client_provider_client_metadata(&req),
        "clientProviderClientInformation" => op_client_provider_client_information(&req),
        "clientProviderSavePart" => op_client_provider_save_part(&req),
        "clientProviderSaveTokens" => op_client_provider_save_tokens(&req),
        "clientProviderSaveClientInformation" => op_client_provider_save_client_information(&req),
        "clientProviderTokens" => op_client_provider_tokens(&req),
        "clientProviderRefreshPrepare" => op_client_provider_refresh_prepare(&req),
        "clientProviderRefreshFailure" => op_client_provider_refresh_failure(&req),
        "clientProviderDiscoveryFromStored" => op_client_provider_discovery_from_stored(&req),
        "clientProviderSaveDiscovery" => op_client_provider_save_discovery(&req),
        "clientProviderInvalidateCredentials" => op_client_provider_invalidate_credentials(&req),
        "clientProviderOtherAddress" => op_client_provider_other_address(&req),
        "clientProviderRegistrationUrl" => op_client_provider_registration_url(&req),
        "clientProviderAuthorizationUrl" => op_client_provider_authorization_url(&req),
        "metadataStatusAcceptable" => op_metadata_status_acceptable(&req),
        "authorizationServerChoice" => op_authorization_server_choice(&req),
        "urlQueryParam" => op_url_query_param(&req),
        "queryParam" => op_query_param(&req),
        "readableAnswerInspect" => op_readable_answer_inspect(&req),
        "readableAnswerBody" => op_readable_answer_body(&req),
        "registrationRequest" => op_registration_request(&req),
        "registrationRefusesDeepLink" => op_registration_refuses_deep_link(&req),
        "registrationDocumentReplacesRefusal" => op_registration_document_replaces_refusal(&req),
        "registrationOfflineAccessBody" => op_registration_offline_access_body(&req),
        "clientProviderOtherPathBody" => op_client_provider_other_path_body(&req),
        "clientProviderOtherRedirectBodies" => op_client_provider_other_redirect_bodies(&req),
        "registrationReplacesAddress" => op_registration_replaces_address(&req),
        "registrationWithoutNullFields" => op_registration_without_null_fields(&req),

        "revokeTokenAuth" => op_revoke_token_auth(&req),
        "oauthRecordPresence" => op_oauth_record_presence(&req),
        "oauthSignedInCheck" => op_oauth_signed_in_check(&req),
        "oauthAppSummary" => op_oauth_app_summary(&req),
        "oauthSaveSignInApp" => op_oauth_save_sign_in_app(&req),
        "oauthRemoveSignInApp" => op_oauth_remove_sign_in_app(&req),
        "oauthEnd" => op_oauth_end(&req),
        "oauthRenewalFailure" => op_oauth_renewal_failure(&req),
        "oauthScopeRefusal" => op_oauth_scope_refusal(&req),
        "oauthRevocationClient" => op_oauth_revocation_client(&req),
        "oauthAccessTokenStart" => op_oauth_access_token_start(&req),
        "oauthAccessTokenAfter" => op_oauth_access_token_after(&req),
        "oauthRefreshAccessStart" => op_oauth_refresh_access_start(&req),
        "oauthRefreshAccessAfter" => op_oauth_refresh_access_after(&req),
        "oauthSignInOfferClient" => op_oauth_sign_in_offer_client(&req),
        "acceptsNewClientDecision" => op_accepts_new_client(&req),
        "builtInMcpClientsDefault" => op_built_in_mcp_clients_default(&req),
        "builtInMcpClientDefault" => op_built_in_mcp_client_default(&req),
        "signInAppRedirectUrlDefault" => op_sign_in_app_redirect_url_default(&req),
        "oauthStateCreate" => op_oauth_state_create(&req),
        "oauthStateDrop" => op_oauth_state_drop(&req),
        "oauthStateGeneration" => op_oauth_state_generation(&req),
        "oauthStateInvalidate" => op_oauth_state_invalidate(&req),
        "oauthStateCurrent" => op_oauth_state_current(&req),
        "oauthOpenedElsewhereAdd" => op_oauth_opened_elsewhere_add(&req),
        "oauthOpenedElsewhereHas" => op_oauth_opened_elsewhere_has(&req),
        "oauthOpenedElsewhereDelete" => op_oauth_opened_elsewhere_delete(&req),
        "oauthOpenedElsewhereClear" => op_oauth_opened_elsewhere_clear(&req),
        "oauthSignInUnanswered" => op_oauth_sign_in_unanswered(&req),
        "oauthUnansweredSave" => op_oauth_unanswered_save(&req),
                "pNew" => op_p_new(&req),
        "pDrop" => op_p_drop(&req),
        "pDeep" => op_p_deep(&req),
        "pRedirect" => op_p_redirect(&req),
        "pMeta" => op_p_meta(&req),
        "pInfo" => op_p_info(&req),
        "pOpR" => op_p_opened_r(&req),
        "pOpU" => op_p_opened_u(&req),
        "pRegPend" => op_p_reg_pend(&req),
        "pRegUnsup" => op_p_reg_unsup(&req),
        "pSignMiss" => op_p_sign_miss(&req),
        "pOtherRes" => op_p_other_res(&req),
        "pRegCode" => op_p_reg_code(&req),
        "pRefused" => op_p_refused(&req),
        "pServerHost" => op_p_server_host(&req),
        "pRegUrl" => op_p_reg_url(&req),
        "pRegOff" => op_p_reg_off(&req),
        "pRegReds" => op_p_reg_reds(&req),
        "pRegRefuse" => op_p_reg_refuse(&req),
        "pRegResult" => op_p_reg_result(&req),
        "pRegPath" => op_p_reg_path(&req),
        "pBegin" => op_p_begin(&req),
        "pSaveInfo" => op_p_save_info(&req),
        "pTokens" => op_p_tokens(&req),
        "pSaveTokens" => op_p_save_tokens(&req),
        "pPrep" => op_p_prep(&req),
        "pFail" => op_p_fail(&req),
        "pSecret" => op_p_secret(&req),
        "pSecrets" => op_p_secrets(&req),
        "pAuth" => op_p_auth(&req),
        "pRestore" => op_p_restore(&req),
        "pSaveDisc" => op_p_save_disc(&req),
        "pDisc" => op_p_disc(&req),
        "pSaveCode" => op_p_save_code(&req),
        "pCodeV" => op_p_code_v(&req),
        "pInv" => op_p_inv(&req),
        "pRevokeReq" => op_p_revoke_request(&req),
        _ => return Err(invalid()),
    };
    let value = value?;
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}
