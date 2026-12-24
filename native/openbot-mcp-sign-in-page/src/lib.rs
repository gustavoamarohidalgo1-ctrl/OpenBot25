use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn encode_parens(text: &str) -> String {
    let mut out = String::new();
    for character in text.chars() {
        match character {
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '`' => out.push_str("%60"),
            _ => out.push(character),
        }
    }
    out
}

fn encode_backticks(text: &str) -> String {
    text.replace('`', "%60")
}

struct SignInPageInput<'a> {
    present: bool,
    href: &'a str,
    protocol: &'a str,
    hostname: &'a str,
    has_username: bool,
    has_password: bool,
    origin: &'a str,
    pathname: &'a str,
}

fn sign_in_page(input: &SignInPageInput) -> Value {
    let present = input.present;
    let href = input.href;
    let protocol = input.protocol;
    let hostname = input.hostname;
    let has_username = input.has_username;
    let has_password = input.has_password;
    let origin = input.origin;
    let pathname = input.pathname;
    if !present {
        return Value::Null;
    }
    if protocol != "https:" || hostname.is_empty() || has_username || has_password {
        return Value::Null;
    }
    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(encode_parens(href)));
    out.insert(
        "address".to_string(),
        Value::String(encode_backticks(&format!("{origin}{pathname}"))),
    );
    Value::Object(out)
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

struct UrlFields {
    href: String,
    protocol: String,
    hostname: String,
    has_username: bool,
    has_password: bool,
    origin: String,
    pathname: String,
}

fn parse_url_fields(input: &str) -> Option<UrlFields> {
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
    let protocol = format!("{scheme}:");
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
        let encoded_path = percent_encode(path, false);
        let mut href = format!("{scheme}:{encoded_path}");
        if let Some(query) = query.filter(|value| !value.is_empty()) {
            href.push('?');
            href.push_str(&percent_encode(query, false));
        }
        if let Some(fragment) = fragment {
            href.push('#');
            href.push_str(&percent_encode(fragment, false));
        }
        return Some(UrlFields {
            href,
            protocol,
            hostname: String::new(),
            has_username: false,
            has_password: false,
            origin: "null".to_string(),
            pathname: encoded_path,
        });
    }
    let mut authority_and_path = rest;
    while let Some(stripped) = authority_and_path.strip_prefix(['/', '\\']) {
        authority_and_path = stripped;
    }
    let authority_end = authority_and_path
        .find(|ch: char| matches!(ch, '/' | '\\' | '?' | '#'))
        .unwrap_or(authority_and_path.len());
    let authority = &authority_and_path[..authority_end];
    let tail = &authority_and_path[authority_end..];
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((info, host)) => (Some(info), host),
        None => (None, authority),
    };
    let (has_username, has_password) = match userinfo {
        Some(info) => {
            let (name, password) = match info.split_once(':') {
                Some((name, password)) => (name, Some(password)),
                None => (info, None),
            };
            (!name.is_empty(), password.is_some_and(|value| !value.is_empty()))
        }
        None => (false, false),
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
    let hostname = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(&host)
        .to_string();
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
    let port_serialized = match port_value.filter(|value| Some(*value) != default_port) {
        Some(value) => format!(":{value}"),
        None => String::new(),
    };
    let origin = format!("{scheme}://{host}{port_serialized}");
    let mut href = format!("{scheme}://{userinfo_text}{host}{port_serialized}{path}");
    if let Some(query) = &query {
        href.push('?');
        href.push_str(&percent_encode(query, true));
    }
    if let Some(fragment) = &fragment {
        href.push('#');
        href.push_str(&percent_encode(fragment, false));
    }
    Some(UrlFields { href, protocol, hostname, has_username, has_password, origin, pathname: path })
}

fn sign_in_page_all(request: &Value) -> Result<Value, String> {
    let fields = request.get("url").and_then(Value::as_str).and_then(parse_url_fields);
    let input = match &fields {
        Some(fields) => SignInPageInput {
            present: true,
            href: &fields.href,
            protocol: &fields.protocol,
            hostname: &fields.hostname,
            has_username: fields.has_username,
            has_password: fields.has_password,
            origin: &fields.origin,
            pathname: &fields.pathname,
        },
        None => SignInPageInput {
            present: false,
            href: "",
            protocol: "",
            hostname: "",
            has_username: false,
            has_password: false,
            origin: "",
            pathname: "",
        },
    };
    value_result(sign_in_page(&input))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "signInPageDecision" => {
            let present = request.get("present").and_then(Value::as_bool).unwrap_or(false);
            let field = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("");
            let input = SignInPageInput {
                present,
                href: field("href"),
                protocol: field("protocol"),
                hostname: field("hostname"),
                has_username: request.get("hasUsername").and_then(Value::as_bool).unwrap_or(false),
                has_password: request.get("hasPassword").and_then(Value::as_bool).unwrap_or(false),
                origin: field("origin"),
                pathname: field("pathname"),
            };
            value_result(sign_in_page(&input))
        }
        "signInPageAll" => sign_in_page_all(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_sign_in_page_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_sign_in_page_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
