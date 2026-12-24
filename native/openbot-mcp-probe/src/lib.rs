use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const CREDENTIAL_PARTS: [&str; 4] = ["auth", "key", "token", "secret"];

fn has_credential_header(headers: &[Value]) -> Result<bool, String> {
    for header in headers {
        let header = header.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let key = header.get("key").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        let value = header.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        let lowered = key.to_lowercase();
        if CREDENTIAL_PARTS.iter().any(|part| lowered.contains(part)) && !value.trim().is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn bounded_error(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= limit {
        return text.to_string();
    }
    let mut out = String::from_utf16_lossy(&units[..limit.saturating_sub(1)]);
    out.push('…');
    out
}

fn mp_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn mp_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn mp_flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

fn mp_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn mp_op_describe_probe_failure(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    if mp_flag(&f, "cancelled") {
        return mp_string_result(mp_text(&f, "cancelledText"));
    }
    if let Some(text) = mp_opt_text(&f, "otherAddressText") {
        return mp_string_result(text);
    }
    if mp_flag(&f, "signInServerMissing") {
        return mp_string_result(mp_text(&f, "bearerKeyText"));
    }
    if mp_flag(&f, "hasSignIn") && mp_flag(&f, "registrationRefusal") {
        return mp_string_result(mp_text(
            &f,
            if mp_flag(&f, "registrationUnsupported") {
                "registrationUnavailableText"
            } else {
                "registrationRefusedText"
            },
        ));
    }
    if mp_flag(&f, "accountRefused") {
        return mp_string_result(mp_text(&f, "accountRefusedText"));
    }
    let status = f.get("status").and_then(Value::as_i64);
    if mp_flag(&f, "hasSignIn") && status == Some(401) {
        return mp_string_result(mp_text(&f, "notAcceptedText"));
    }
    if mp_flag(&f, "exchangeFailed") && mp_flag(&f, "isInvalidGrant") {
        return mp_string_result(mp_text(&f, "grantRefusedText"));
    }
    if mp_flag(&f, "exchangeFailed") && status.map_or(false, |code| (400..500).contains(&code)) {
        return mp_string_result(mp_text(&f, "notAcceptedText"));
    }
    if mp_flag(&f, "challenge401BearerKeyOnly") {
        return mp_string_result(mp_text(&f, "bearerKeyText"));
    }
    if mp_flag(&f, "bearerNoCredential") {
        if let Some(described) = mp_opt_text(&f, "described") {
            return mp_string_result(described);
        }
    }
    mp_string_result(mp_text(&f, "fallbackText"))
}

fn mp_op_refuses_signed_in_account(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let refused = mp_flag(&f, "is403")
        && !mp_flag(&f, "exchangeFailed")
        && !mp_flag(&f, "insufficientScope")
        && (mp_flag(&f, "signedIn") || (mp_flag(&f, "hasAuthorization") && !mp_flag(&f, "hasCredential")));
    mp_string_result(if refused { "true".to_string() } else { "false".to_string() })
}

fn mp_op_describe_sign_in_challenge(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let place = f.get("place").and_then(Value::as_str).unwrap_or("");
    if f.get("place").map_or(true, Value::is_null) {
        return mp_string_result("null".to_string());
    }
    if !mp_flag(&f, "normalizedOk") {
        return mp_string_result(mp_text(&f, "needsHttpsText"));
    }
    mp_string_result(mp_text(
        &f,
        if place == "host" {
            "onHostText"
        } else {
            "requiredText"
        },
    ))
}

fn mp_url_split(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let tail = &rest[authority_end..];
    Some((scheme.to_string(), format!("{}{}", authority, tail)))
}

fn mp_op_https_address(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let final_url = mp_text(&f, "finalUrl");
    let url = mp_text(&f, "url");
    let chosen = if final_url.starts_with("https:") && mp_url_split(&final_url).is_some() {
        final_url.clone()
    } else {
        url.clone()
    };
    let Some((_scheme, rest)) = mp_url_split(&chosen) else {
        return mp_string_result(chosen);
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];
    let path = tail.split(['?', '#']).next().unwrap_or("");
    mp_string_result(format!("https://{}{}", authority, path))
}

fn mp_op_probe_need(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let status = f.get("status").and_then(Value::as_i64);
    if !matches!(status, Some(401) | Some(403)) {
        return mp_string_result("null".to_string());
    }
    if !mp_flag(&f, "bearer") || mp_flag(&f, "keyOnly") || mp_flag(&f, "hasCredential") {
        return mp_string_result("key".to_string());
    }
    mp_string_result(if mp_flag(&f, "normalizedOk") {
        "sign_in".to_string()
    } else {
        "null".to_string()
    })
}

fn mp_op_authorization_without_scheme(request: &Value) -> Result<Value, String> {
    let headers = request.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
    let found = headers.iter().any(|entry| {
        let Some(record) = entry.as_object() else {
            return false;
        };
        let trimmed = mp_text(record, "value").trim().to_string();
        mp_text(record, "key").trim().to_lowercase() == "authorization"
            && !trimmed.is_empty()
            && !trimmed.chars().any(|ch| ch.is_whitespace())
    });
    mp_string_result(if found { "true".to_string() } else { "false".to_string() })
}

fn mp_op_probe_secrets(request: &Value) -> Result<Value, String> {
    let mut values: Vec<Value> = Vec::new();
    if let Some(auth) = request.get("authorization").and_then(Value::as_str) {
        values.push(Value::String(auth.to_string()));
    }
    if let Some(Value::Array(items)) = request.get("secrets") {
        values.extend(items.iter().cloned());
    }
    mp_string_result(Value::Array(values).to_string())
}

fn mp_url_path(url: &str) -> Option<String> {
    let (_scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let tail = &rest[authority_end..];
    let path = tail.split(['?', '#']).next().unwrap_or("");
    Some(path.to_string())
}

fn mp_op_resource_metadata(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let url = mp_text(&f, "url");
    let path = mp_url_path(&url).unwrap_or_default();
    let trimmed = path.trim_end_matches('/');
    let mut paths: Vec<Value> = Vec::new();
    if !trimmed.is_empty() {
        paths.push(Value::String(format!(
            "/.well-known/oauth-protected-resource{}",
            trimmed
        )));
    }
    paths.push(Value::String("/.well-known/oauth-protected-resource".to_string()));
    paths.push(Value::String("/.well-known/oauth-authorization-server".to_string()));
    mp_string_result(Value::Array(paths).to_string())
}

fn mp_op_sign_in_metadata(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let url = mp_text(&f, "url");
    let path = mp_url_path(&url).unwrap_or_default();
    let trimmed = path.trim_end_matches('/');
    let mut paths: Vec<Value> = Vec::new();
    if !trimmed.is_empty() {
        paths.push(Value::String(format!(
            "/.well-known/oauth-protected-resource{}",
            trimmed
        )));
    }
    paths.push(Value::String("/.well-known/oauth-protected-resource".to_string()));
    paths.push(Value::String("/.well-known/oauth-authorization-server".to_string()));
    paths.push(Value::String("/.well-known/openid-configuration".to_string()));
    mp_string_result(Value::Array(paths).to_string())
}

fn mp_op_lookup_after_refusal(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    mp_string_result(if mp_flag(&f, "insufficientScope") {
        "this-server-or-origin".to_string()
    } else {
        "this-server".to_string()
    })
}

fn mp_op_unreadable_initialize(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let unreadable = !mp_flag(&f, "isTailed") && mp_flag(&f, "isZodError");
    mp_string_result(if unreadable { "true".to_string() } else { "false".to_string() })
}

fn mp_op_server_output(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let output = mp_text(&f, "output");
    let cut = mp_flag(&f, "cut");
    let limit = f.get("limit").and_then(Value::as_i64).unwrap_or(1_000);
    let trimmed = output.trim();
    if !cut && (trimmed.chars().count() as i64) <= limit {
        return mp_string_result(trimmed.to_string());
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let keep_from = if (chars.len() as i64) > limit {
        chars.len() - limit.max(0) as usize
    } else {
        0
    };
    let tail: String = chars[keep_from..].iter().collect();
    mp_string_result(format!("\u{2026}{}", tail))
}

fn mp_op_describe_mcp_error(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let described = mp_text(&f, "described");
    let bridge_url = mp_opt_text(&f, "bridgeUrl");
    if bridge_url.is_none() || !mp_flag(&f, "qualifies") {
        return mp_string_result(described);
    }
    mp_string_result(mp_text(&f, "bridgeText"))
}

fn mp_basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let cut = trimmed.rfind(['/', '\\']).map(|index| index + 1).unwrap_or(0);
    trimmed[cut..].to_string()
}

fn mp_op_mcp_remote_bridge_url(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    if mp_text(&f, "transport") != "stdio" {
        return mp_string_result("null".to_string());
    }
    let mut words: Vec<String> = vec![mp_basename(&mp_text(&f, "command"))];
    if let Some(Value::Array(items)) = f.get("args") {
        words.extend(items.iter().filter_map(Value::as_str).map(|text| text.to_string()));
    }
    let is_bridge = |word: &str| -> bool {
        let trimmed = word.trim();
        let Some(rest) = trimmed.strip_prefix("mcp-remote") else {
            return false;
        };
        rest.is_empty() || rest.starts_with('@')
    };
    let Some(bridge) = words.iter().position(|word| is_bridge(word)) else {
        return mp_string_result("null".to_string());
    };
    for word in words.iter().skip(bridge + 1) {
        let trimmed = word.trim();
        if let Some((scheme, rest)) = trimmed.split_once("://") {
            if scheme == "http" || scheme == "https" {
                let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                let authority = &rest[..authority_end];
                let tail = &rest[authority_end..];
                let path = tail.split(['?', '#']).next().unwrap_or("");
                return mp_string_result(format!("{}://{}{}", scheme, authority, path));
            }
        }
    }
    mp_string_result("null".to_string())
}

fn mp_op_is_package_download_failure(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let output = mp_text(&f, "output");
    let bun_failed = {
        let mut found = false;
        let mut from = 0usize;
        while let Some(index) = output[from..].find("error: ") {
            let start = from + index + "error: ".len();
            let rest = &output[start..];
            let word_end = rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).unwrap_or(rest.len());
            let after = &rest[word_end..];
            if after.starts_with(" downloading package manifest") || after.starts_with(" downloading tarball") {
                found = true;
                break;
            }
            from = start;
            if from >= output.len() {
                break;
            }
        }
        found
    };
    let npm_failed = {
        let codes = ["ECONNRESET", "ECONNREFUSED", "ETIMEDOUT", "ENOTFOUND", "EAI_AGAIN", "ENETUNREACH", "EHOSTUNREACH"];
        let mut found = false;
        let mut from = 0usize;
        while let Some(index) = output[from..].find("npm ") {
            let start = from + index + 4;
            let rest = &output[start..];
            let matched = rest.starts_with("ERR!") || rest.starts_with("error");
            if matched {
                let after = rest.trim_start_matches("ERR!").trim_start_matches("error");
                let trimmed = after.trim_start();
                let trimmed = trimmed.strip_prefix("code ").map_or(trimmed, str::trim_start);
                if codes.iter().any(|code| {
                    trimmed.starts_with(code)
                        && trimmed[code.len()..]
                            .chars()
                            .next()
                            .map_or(true, |ch| !(ch.is_ascii_alphanumeric() || ch == '_'))
                }) {
                    found = true;
                    break;
                }
            }
            from = start;
            if from >= output.len() {
                break;
            }
        }
        found
    };
    mp_string_result(if bun_failed || npm_failed {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

fn mp_op_describe_connection_failure(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let chain = f.get("chain").and_then(Value::as_array).cloned().unwrap_or_default();
    for entry in &chain {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let code = record.get("code").and_then(Value::as_str).unwrap_or("");
        if mp_flag(record, "loopbackRefused") {
            return mp_string_result(format!("LOCALOFF:{}", mp_text(record, "origin")));
        }
        if code == "EACCES" || code == "EPERM" {
            return mp_string_result("__BLOCKED__".to_string());
        }
        if !code.is_empty() && mp_flag(record, "untrusted") {
            return mp_string_result("__CERT__".to_string());
        }
        if mp_flag(record, "protocolMismatch") {
            return mp_string_result("__INCOMPATIBLE__".to_string());
        }
    }
    mp_string_result("null".to_string())
}

fn mp_op_is_github_tool_server_unreachable(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let marker = mp_text(&f, "marker");
    let found = f
        .get("chain")
        .and_then(Value::as_array)
        .map_or(false, |items| {
            items.iter().any(|entry| {
                entry
                    .as_object()
                    .map_or(false, |record| mp_flag(record, "isStreamable") && mp_text(record, "message").contains(&marker))
            })
        });
    mp_string_result(if found { "true".to_string() } else { "false".to_string() })
}

fn mp_op_is_protocol_mismatch(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let mismatched = if mp_flag(&f, "isStreamable") {
        matches!(f.get("streamableCode").and_then(Value::as_i64), Some(-1) | Some(405))
    } else {
        mp_text(&f, "name") == "HTTPParserError"
            || f.get("code").and_then(Value::as_str).map_or(false, |code| code.starts_with("HPE_"))
    };
    mp_string_result(if mismatched { "true".to_string() } else { "false".to_string() })
}

fn mp_op_is_registration_refusal(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let status = f.get("status").and_then(Value::as_i64);
    let refused = mp_flag(&f, "unsupported")
        || matches!(status, Some(401) | Some(403))
        || mp_flag(&f, "redirectRefused")
        || (mp_flag(&f, "registrationFailed") || status.is_some())
            && (mp_flag(&f, "isAccessDenied")
                || mp_flag(&f, "isUnauthorizedClient")
                || mp_flag(&f, "isInvalidClient")
                || mp_flag(&f, "isInvalidClientMetadata")
                || matches!(f.get("errorStatus").and_then(Value::as_i64), Some(401) | Some(403)));
    mp_string_result(if refused { "true".to_string() } else { "false".to_string() })
}

fn mp_op_http_status_message(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    let status = f.get("status").and_then(Value::as_i64).unwrap_or(0);
    if status == 401 || status == 403 {
        return mp_string_result(mp_text(&f, "credentialsText"));
    }
    if status == 404 || status == 410 {
        return mp_string_result(mp_text(&f, "urlText"));
    }
    if status >= 500 && f.get("host").and_then(Value::as_str).map_or(false, |host| !host.is_empty()) {
        return mp_string_result(mp_text(&f, "temporaryText"));
    }
    mp_string_result(format!("The server answered {}.", status))
}

fn mp_op_mcp_server_host(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    if mp_text(&f, "transport") != "http" {
        return mp_string_result("null".to_string());
    }
    let url = mp_text(&f, "url");
    let Some((_scheme, rest)) = url.split_once("://") else {
        return mp_string_result("null".to_string());
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let hostname = match host.strip_prefix('[') {
        Some(_) => host.to_string(),
        None => host.split(':').next().unwrap_or(host).to_string(),
    };
    if hostname.is_empty() {
        mp_string_result("null".to_string())
    } else {
        mp_string_result(hostname)
    }
}

fn mp_op_http_status(request: &Value) -> Result<Value, String> {
    let f = request.as_object().cloned().unwrap_or_default();
    if !mp_flag(&f, "isError") {
        return mp_string_result("null".to_string());
    }
    if let Some(code) = f.get("code").and_then(Value::as_i64) {
        if (100..600).contains(&code) {
            return mp_string_result(code.to_string());
        }
    }
    let message = mp_text(&f, "message");
    let chars: Vec<char> = message.chars().collect();
    let word_char = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    let mut index = 0usize;
    while index + 2 < chars.len() {
        let is_status = (chars[index] == '4' || chars[index] == '5')
            && chars[index + 1].is_ascii_digit()
            && chars[index + 2].is_ascii_digit();
        let before_ok = index == 0 || !word_char(chars[index - 1]);
        let after_ok = index + 3 >= chars.len() || !word_char(chars[index + 3]);
        if is_status && before_ok && after_ok {
            let text: String = chars[index..index + 3].iter().collect();
            return mp_string_result(text);
        }
        index += 1;
    }
    mp_string_result("null".to_string())
}

fn mp_op_is_connection_closed(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = record.get("isMcpError") == Some(&Value::Bool(true))
        && record.get("code").and_then(Value::as_i64) == Some(-32000);
    mp_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "isConnectionClosed" => {
            let value = mp_op_is_connection_closed(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "describeProbeFailure" => {
            result.insert("value".to_string(), Value::String(mp_op_describe_probe_failure(&Value::Object(record.clone()))?.get("value").and_then(Value::as_str).unwrap_or("").to_string()));
        }
        "refusesSignedInAccount" => {
            let value = mp_op_refuses_signed_in_account(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "describeSignInChallenge" => {
            let value = mp_op_describe_sign_in_challenge(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "httpsAddress" => {
            let value = mp_op_https_address(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "probeNeed" => {
            let value = mp_op_probe_need(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "authorizationWithoutScheme" => {
            let value = mp_op_authorization_without_scheme(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "probeSecrets" => {
            let value = mp_op_probe_secrets(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "resourceMetadata" => {
            let value = mp_op_resource_metadata(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "signInMetadata" => {
            let value = mp_op_sign_in_metadata(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "lookupAfterRefusal" => {
            let value = mp_op_lookup_after_refusal(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "unreadableInitialize" => {
            let value = mp_op_unreadable_initialize(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "serverOutput" => {
            let value = mp_op_server_output(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "describeMcpError" => {
            let value = mp_op_describe_mcp_error(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "mcpRemoteBridgeUrl" => {
            let value = mp_op_mcp_remote_bridge_url(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "isPackageDownloadFailure" => {
            let value = mp_op_is_package_download_failure(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "describeConnectionFailure" => {
            let value = mp_op_describe_connection_failure(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "isGitHubToolServerUnreachable" => {
            let value = mp_op_is_github_tool_server_unreachable(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "isProtocolMismatch" => {
            let value = mp_op_is_protocol_mismatch(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "isRegistrationRefusal" => {
            let value = mp_op_is_registration_refusal(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "httpStatusMessage" => {
            let value = mp_op_http_status_message(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "mcpServerHost" => {
            let value = mp_op_mcp_server_host(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "httpStatus" => {
            let value = mp_op_http_status(&Value::Object(record.clone()))?;
            result.insert("value".to_string(), value.get("value").cloned().unwrap_or(Value::Null));
        }
        "hasCredentialHeader" => {
            let headers = record.get("headers").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("has".to_string(), Value::Bool(has_credential_header(headers)?));
        }
        "describeError" => {
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            let flag = |key: &str| -> bool { record.get(key).and_then(Value::as_bool) == Some(true) };
            let text_of = |key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            if flag("isTimeout") {
                return finish(serde_json::json!({
                    "key": "timeout",
                    "seconds": record.get("timeoutSeconds").and_then(Value::as_i64).unwrap_or(0),
                }));
            }
            if flag("isUnauthorized") {
                return finish(serde_json::json!({ "key": "signIn" }));
            }
            if flag("isExit") && flag("downloadFailed") {
                return finish(serde_json::json!({ "key": "downloadFailed" }));
            }
            if flag("isExit") {
                return finish(serde_json::json!({ "key": "exitedWithOutput", "detail": text_of("exitOutput") }));
            }
            let transport = text_of("transport");
            if transport == "stdio" && flag("connectionClosed") {
                return finish(serde_json::json!({ "key": "exited" }));
            }
            if transport == "http" {
                if let Some(described) = record.get("described").and_then(Value::as_str) {
                    return finish(serde_json::json!({ "key": "described", "text": described }));
                }
            }
            if flag("githubUnreachable") {
                return finish(serde_json::json!({ "key": "github" }));
            }
            if let Some(status) = record.get("httpStatus").and_then(Value::as_i64) {
                return finish(serde_json::json!({ "key": "httpStatus", "status": status }));
            }
            if transport == "http" && flag("isNetworkFailure") {
                return finish(serde_json::json!({ "key": "networkUnreachable" }));
            }
            if transport == "http" && flag("isInitializeUnreadable") {
                return finish(serde_json::json!({
                    "key": if flag("hasCredential") { "keyNotAccepted" } else { "incompatible" },
                }));
            }
            let message = text_of("message");
            if message.contains("ENOENT") {
                return finish(serde_json::json!({ "key": "commandNotFound", "command": text_of("command") }));
            }
            result.insert("value".to_string(), Value::String(serde_json::json!({ "key": "fallback", "text": text_of("redactedMessage") }).to_string()));
        }
        "boundedError" => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let limit = record.get("limit").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let limit = usize::try_from(limit).map_err(|_| "invalidRequest".to_string())?;
            result.insert("text".to_string(), Value::String(bounded_error(text, limit)));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_probe_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_probe_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
