#[path = "../../openbot-native/src/utf16_text.rs"]
#[allow(dead_code)]
mod utf16_text;

use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use utf16_text::{js_trim, utf16_head, utf16_len};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn required_count(request: &Value, field: &str) -> Result<i64, String> {
    let value = match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if value < 0 {
        return Err(invalid());
    }
    Ok(value)
}

fn trim_ascii(text: &str) -> &str {
    js_trim(text)
}

const HOSTNAME_LIMIT: usize = 253;
const BROWSER_URL_LIMIT: usize = 8192;
const HOSTED_SITE_SUFFIX: &str = ".openbot.site";
const HOSTED_SITE_LOCALHOST_SUFFIX: &str = ".openbot.localhost";
const IDENTIFIER_LIMIT: i64 = 128;
const PATH_LIMIT: usize = 4096;
const TITLE_LIMIT: usize = 120;
const DESCRIPTION_LIMIT: usize = 500;

fn is_hostname_chars(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'.' | b'_'))
}

fn is_hosted_site_hostname(value: &str) -> bool {
    if value.is_empty() || utf16_len(value) > HOSTNAME_LIMIT || value.to_lowercase() != value {
        return false;
    }
    is_hostname_chars(value) && value.ends_with(HOSTED_SITE_SUFFIX)
}

fn hosted_site_marker_hostname(value: &str) -> Option<String> {
    if is_hosted_site_hostname(value) {
        Some(value.to_string())
    } else {
        None
    }
}

struct ParsedHttpUrl {
    scheme: String,
    hostname: String,
    port: Option<u32>,
    pathname: String,
    has_search: bool,
    has_hash: bool,
}

fn parse_http_url(value: &str) -> Option<ParsedHttpUrl> {
    if utf16_len(value) > BROWSER_URL_LIMIT {
        return None;
    }
    if value
        .chars()
        .any(|character| character.is_whitespace() || character.is_control() || character == '\\')
    {
        return None;
    }
    let (scheme_raw, rest) = value.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let remainder = &rest[authority_end..];
    if authority.is_empty() {
        return None;
    }
    let (credentials, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, host_port)) => (userinfo, host_port),
        None => ("", authority),
    };
    if !credentials.is_empty() {
        let (username, password) = match credentials.split_once(':') {
            Some((user, pass)) => (user, pass),
            None => (credentials, ""),
        };
        if !username.is_empty() || !password.is_empty() {
            return None;
        }
    }
    if hostport.is_empty() || hostport.starts_with('[') {
        return None;
    }
    let (host_raw, port_raw) = match hostport.split_once(':') {
        Some((host, port)) => {
            if port.contains(':') {
                return None;
            }
            (host, Some(port))
        }
        None => (hostport, None),
    };
    if host_raw.is_empty() {
        return None;
    }
    let hostname = host_raw.to_ascii_lowercase();
    if !is_hostname_chars(&hostname) {
        return None;
    }
    let mut port = None;
    if let Some(port_text) = port_raw
        && !port_text.is_empty()
    {
        if !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let parsed: u32 = port_text.parse().ok()?;
        if parsed > 65_535 {
            return None;
        }
        let default_port = if scheme == "https" { 443 } else { 80 };
        if parsed != default_port {
            port = Some(parsed);
        }
    }
    let (pathname, tail) = if let Some(rest) = remainder.strip_prefix('/') {
        let path_end = rest.find(['?', '#']).unwrap_or(rest.len());
        (format!("/{}", &rest[..path_end]), &rest[path_end..])
    } else if remainder.is_empty() || remainder.starts_with('?') || remainder.starts_with('#') {
        ("/".to_string(), remainder)
    } else {
        return None;
    };
    let mut has_search = false;
    let mut has_hash = false;
    if let Some(rest) = tail.strip_prefix('?') {
        let (query, after_hash) = match rest.split_once('#') {
            Some((query, hash)) => (query, Some(hash)),
            None => (rest, None),
        };
        has_search = !query.is_empty();
        if let Some(hash) = after_hash {
            has_hash = !hash.is_empty();
        }
    } else if let Some(rest) = tail.strip_prefix('#') {
        has_hash = !rest.is_empty();
    } else if !tail.is_empty() {
        return None;
    }
    Some(ParsedHttpUrl {
        scheme,
        hostname,
        port,
        pathname,
        has_search,
        has_hash,
    })
}

fn is_hosted_site_conversation_event_url(value: &str, hostname: &str) -> bool {
    if utf16_len(value) > BROWSER_URL_LIMIT || !is_hosted_site_hostname(hostname) {
        return false;
    }
    let Some(parsed) = parse_http_url(value) else {
        return false;
    };
    if parsed.pathname != "/" || parsed.has_search || parsed.has_hash {
        return false;
    }
    if parsed.scheme == "https" {
        return parsed.hostname == hostname && parsed.port.is_none();
    }
    if parsed.scheme != "http" {
        return false;
    }
    let Some(port) = parsed.port else {
        return false;
    };
    if !(1_024..=65_535).contains(&port) {
        return false;
    }
    let label = hostname.strip_suffix(HOSTED_SITE_SUFFIX).unwrap_or("");
    parsed.hostname == format!("{label}{HOSTED_SITE_LOCALHOST_SUFFIX}")
}

fn mutation_tool_op(request: &Value) -> Result<Value, String> {
    let value = required_string(request, "value")?;
    let is_tool = matches!(value.as_str(), "publish_site" | "replace_site" | "delete_site");
    let mut result = Map::new();
    result.insert("isTool".to_string(), Value::Bool(is_tool));
    Ok(Value::Object(result))
}

fn action_for_tool_op(request: &Value) -> Result<Value, String> {
    let tool = required_string(request, "tool")?;
    let action = match tool.as_str() {
        "publish_site" => "publish",
        "replace_site" => "replace",
        _ => "delete",
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn tool_for_action_op(request: &Value) -> Result<Value, String> {
    let action = required_string(request, "action")?;
    let tool = match action.as_str() {
        "publish" => "publish_site",
        "replace" => "replace_site",
        _ => "delete_site",
    };
    let mut result = Map::new();
    result.insert("tool".to_string(), Value::String(tool.to_string()));
    Ok(Value::Object(result))
}

fn event_ids_op(request: &Value) -> Result<Value, String> {
    let operation_id = required_string(request, "operationId")?;
    let status = required_string(request, "status")?;
    let agent_id = optional_string(request, "agentId")?;
    let mut result = Map::new();
    result.insert(
        "messageId".to_string(),
        Value::String(format!("hosted-site-event:{operation_id}:{status}")),
    );
    result.insert(
        "commandId".to_string(),
        agent_id.map_or(Value::Null, |agent| {
            Value::String(format!("hosted-site-event:{agent}:{operation_id}:{status}"))
        }),
    );
    Ok(Value::Object(result))
}

fn event_details_map(
    title_raw: &str,
    hostname_raw: &str,
    url_raw: &str,
    site_id_raw: &str,
    identifier_limit: i64,
) -> Map<String, Value> {
    let marker = hosted_site_marker_hostname(hostname_raw);
    let url_valid = marker
        .as_deref()
        .is_some_and(|hostname| is_hosted_site_conversation_event_url(url_raw, hostname));
    let trimmed_title = trim_ascii(title_raw);
    let trimmed_hostname = trim_ascii(hostname_raw);
    let title_source: &str = if !trimmed_title.is_empty() {
        trimmed_title
    } else if !trimmed_hostname.is_empty() {
        trimmed_hostname
    } else {
        "Hosted site"
    };
    let sliced: String = utf16_head(title_source, 120).to_string();
    let trimmed_sliced = trim_ascii(&sliced);
    let title = if trimmed_sliced.is_empty() {
        "Hosted site".to_string()
    } else {
        trimmed_sliced.to_string()
    };
    let hostname_out: Option<String> = if url_valid { marker } else { None };
    let url_out: Option<String> = if hostname_out.is_some() {
        Some(url_raw.to_string())
    } else {
        None
    };
    let site_id_out: Option<String> = {
        let trimmed = trim_ascii(site_id_raw).to_string();
        if !trimmed.is_empty() && (utf16_len(site_id_raw) as i64) <= identifier_limit {
            Some(trimmed)
        } else {
            None
        }
    };
    let mut details = Map::new();
    details.insert(
        "siteId".to_string(),
        site_id_out.map_or(Value::Null, Value::String),
    );
    details.insert("title".to_string(), Value::String(title));
    details.insert(
        "hostname".to_string(),
        hostname_out.map_or(Value::Null, Value::String),
    );
    details.insert("url".to_string(), url_out.map_or(Value::Null, Value::String));
    details
}

fn event_details_op(request: &Value) -> Result<Value, String> {
    let title_raw = required_string(request, "title")?;
    let hostname_raw = required_string(request, "hostname")?;
    let url_raw = required_string(request, "url")?;
    let site_id_raw = required_string(request, "siteId")?;
    let identifier_limit = required_count(request, "identifierLimit")?;
    let details = event_details_map(
        &title_raw,
        &hostname_raw,
        &url_raw,
        &site_id_raw,
        identifier_limit,
    );
    let mut result = Map::new();
    result.insert("details".to_string(), Value::Object(details));
    Ok(Value::Object(result))
}

fn error_result(message: &str) -> Value {
    let mut out = Map::new();
    out.insert("error".to_string(), Value::String(message.to_string()));
    Value::Object(out)
}

fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

fn map_str<'a>(map: &'a Map<String, Value>, field: &str) -> Result<&'a str, String> {
    match map.get(field) {
        Some(Value::String(text)) => Ok(text),
        _ => Err(invalid()),
    }
}

fn is_identifier(value: &str) -> bool {
    let length = utf16_len(value);
    length > 0 && length <= IDENTIFIER_LIMIT as usize
}

fn is_valid_event_details(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let site_ok = match map.get("siteId") {
        Some(Value::Null) => true,
        Some(Value::String(site_id)) => is_identifier(site_id),
        _ => false,
    };
    if !site_ok {
        return false;
    }
    let title_ok = match map.get("title") {
        Some(Value::String(title)) => {
            utf16_len(title) <= TITLE_LIMIT && !js_trim(title).is_empty()
        }
        _ => false,
    };
    if !title_ok {
        return false;
    }
    let hostname_value = map.get("hostname");
    let hostname_ok = match hostname_value {
        Some(Value::Null) => true,
        Some(Value::String(hostname)) => is_hosted_site_hostname(hostname),
        _ => false,
    };
    if !hostname_ok {
        return false;
    }
    let url_ok = match (map.get("url"), hostname_value) {
        (Some(Value::Null), _) => true,
        (Some(Value::String(url)), Some(Value::String(hostname))) => {
            is_hosted_site_conversation_event_url(url, hostname)
        }
        _ => false,
    };
    if !url_ok {
        return false;
    }
    match hostname_value {
        Some(Value::Null) => matches!(map.get("url"), Some(Value::Null)),
        _ => true,
    }
}

fn event_item_type(
    action: &str,
    status: &str,
    operation_id: &str,
) -> Result<String, &'static str> {
    if !is_identifier(operation_id) {
        return Err("A valid hosted site operation id is required.");
    }
    let item_type = format!("hosted-site-event:{action}:{status}:{operation_id}");
    if utf16_len(&item_type) > IDENTIFIER_LIMIT as usize {
        return Err("The hosted site event item type is too long.");
    }
    Ok(item_type)
}

fn site_event_details_from_site(site: &Value, site_id: &str) -> Result<Value, String> {
    let map = site.as_object().ok_or_else(invalid)?;
    let title = map_str(map, "title")?;
    let hostname = map_str(map, "hostname")?;
    let url = map_str(map, "url")?;
    Ok(Value::Object(event_details_map(
        title,
        hostname,
        url,
        site_id,
        IDENTIFIER_LIMIT,
    )))
}

fn site_id_for(site: &Value, explicit: Option<&str>) -> Result<String, String> {
    match explicit {
        Some(site_id) => Ok(site_id.to_string()),
        None => {
            let map = site.as_object().ok_or_else(invalid)?;
            Ok(map_str(map, "id")?.to_string())
        }
    }
}

fn site_tool_string(
    args: &Map<String, Value>,
    field: &str,
    limit: usize,
) -> Result<String, Value> {
    let Some(Value::String(raw)) = args.get(field) else {
        return Err(error_result(&format!("{field} is required.")));
    };
    let trimmed = js_trim(raw);
    if trimmed.is_empty() {
        return Err(error_result(&format!("{field} is required.")));
    }
    if utf16_len(raw) > limit {
        return Err(error_result(&format!("{field} is too long.")));
    }
    Ok(trimmed.to_string())
}

fn parse_spa_fallback(args: &Map<String, Value>) -> Result<Option<bool>, Value> {
    match args.get("spaFallback") {
        None => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(error_result("spaFallback must be a boolean.")),
    }
}

fn site_input(
    source_path: &str,
    title: &str,
    description: &str,
    spa_fallback: Option<bool>,
    site_id: Option<&str>,
) -> Value {
    let mut input = Map::new();
    input.insert(
        "sourcePath".to_string(),
        Value::String(source_path.to_string()),
    );
    input.insert("title".to_string(), Value::String(title.to_string()));
    input.insert(
        "description".to_string(),
        Value::String(description.to_string()),
    );
    if let Some(flag) = spa_fallback {
        input.insert("spaFallback".to_string(), Value::Bool(flag));
    }
    if let Some(site_id) = site_id {
        input.insert("siteId".to_string(), Value::String(site_id.to_string()));
    }
    Value::Object(input)
}

fn parsed_arguments(
    action: &str,
    site_id: Option<&str>,
    publish: Option<Value>,
    replace: Option<Value>,
) -> Value {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert(
        "siteId".to_string(),
        site_id.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert("publish".to_string(), publish.unwrap_or(Value::Null));
    out.insert("replace".to_string(), replace.unwrap_or(Value::Null));
    Value::Object(out)
}

fn parse_site_arguments_op(request: &Value) -> Result<Value, String> {
    let mode = required_string(request, "mode")?;
    let Some(Value::Object(args)) = request.get("arguments") else {
        return Ok(error_result("Hosted site arguments are required."));
    };
    if mode == "approval" {
        let tool = required_string(request, "tool")?;
        if tool == "delete_site" {
            let site_id = match site_tool_string(args, "siteId", IDENTIFIER_LIMIT as usize) {
                Ok(value) => value,
                Err(error) => return Ok(error),
            };
            return Ok(parsed_arguments("delete", Some(&site_id), None, None));
        }
        let source_path = match site_tool_string(args, "sourcePath", PATH_LIMIT) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let title = match site_tool_string(args, "title", TITLE_LIMIT) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let description = match site_tool_string(args, "description", DESCRIPTION_LIMIT) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let spa_fallback = match parse_spa_fallback(args) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        if tool == "publish_site" {
            let input = site_input(&source_path, &title, &description, spa_fallback, None);
            return Ok(parsed_arguments("publish", None, Some(input), None));
        }
        let site_id = match site_tool_string(args, "siteId", IDENTIFIER_LIMIT as usize) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let action = if tool == "replace_site" {
            "replace"
        } else {
            "delete"
        };
        let input = site_input(
            &source_path,
            &title,
            &description,
            spa_fallback,
            Some(&site_id),
        );
        return Ok(parsed_arguments(
            action,
            Some(&site_id),
            None,
            Some(input),
        ));
    }
    if mode == "mutation" {
        let action = required_string(request, "action")?;
        if action == "delete" {
            let site_id = match site_tool_string(args, "siteId", IDENTIFIER_LIMIT as usize) {
                Ok(value) => value,
                Err(error) => return Ok(error),
            };
            return Ok(parsed_arguments("delete", Some(&site_id), None, None));
        }
        let source_path = match site_tool_string(args, "sourcePath", PATH_LIMIT) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let title = match site_tool_string(args, "title", TITLE_LIMIT) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let description = match site_tool_string(args, "description", DESCRIPTION_LIMIT) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let spa_fallback = match parse_spa_fallback(args) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        if action == "publish" {
            let input = site_input(&source_path, &title, &description, spa_fallback, None);
            return Ok(parsed_arguments("publish", None, Some(input), None));
        }
        let site_id = match site_tool_string(args, "siteId", IDENTIFIER_LIMIT as usize) {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let input = site_input(
            &source_path,
            &title,
            &description,
            spa_fallback,
            Some(&site_id),
        );
        return Ok(parsed_arguments(
            &action,
            Some(&site_id),
            None,
            Some(input),
        ));
    }
    Err(invalid())
}

fn approval_details_op(request: &Value) -> Result<Value, String> {
    let tool = required_string(request, "tool")?;
    let parsed = request.get("parsed").ok_or_else(invalid)?;
    let site = request.get("site").filter(|value| !value.is_null());
    let (source_path, title) = if tool == "delete_site" {
        (String::new(), String::new())
    } else if tool == "publish_site" {
        let publish = parsed.get("publish").ok_or_else(invalid)?;
        (
            optional_string(publish, "sourcePath")?.unwrap_or_default(),
            optional_string(publish, "title")?.unwrap_or_default(),
        )
    } else {
        let replace = parsed.get("replace").ok_or_else(invalid)?;
        (
            optional_string(replace, "sourcePath")?.unwrap_or_default(),
            optional_string(replace, "title")?.unwrap_or_default(),
        )
    };
    let site_id = optional_string(parsed, "siteId")?;
    let mut read = Vec::new();
    let (reason, event_details) = if tool == "delete_site" {
        let site_value = site.ok_or_else(invalid)?;
        let map = site_value.as_object().ok_or_else(invalid)?;
        let hostname = map_str(map, "hostname")?;
        let site_id = site_id.ok_or_else(invalid)?;
        let details = site_event_details_from_site(site_value, &site_id)?;
        if !is_valid_event_details(&details) {
            return Ok(error_result("Valid hosted site event details are required."));
        }
        (
            format!("Delete {hostname} from openbot.site."),
            details,
        )
    } else {
        read.push(Value::String(source_path));
        if tool == "publish_site" {
            let mut details = Map::new();
            details.insert("siteId".to_string(), Value::Null);
            details.insert("title".to_string(), Value::String(title.clone()));
            details.insert("hostname".to_string(), Value::Null);
            details.insert("url".to_string(), Value::Null);
            let details = Value::Object(details);
            if !is_valid_event_details(&details) {
                return Ok(error_result("Valid hosted site event details are required."));
            }
            (
                format!(
                    "Publish {} as a public site on openbot.site.",
                    json_string(&title)
                ),
                details,
            )
        } else {
            let site_value = site.ok_or_else(invalid)?;
            let map = site_value.as_object().ok_or_else(invalid)?;
            let hostname = map_str(map, "hostname")?;
            let site_id = site_id.ok_or_else(invalid)?;
            let details = site_event_details_from_site(site_value, &site_id)?;
            if !is_valid_event_details(&details) {
                return Ok(error_result("Valid hosted site event details are required."));
            }
            let mut details_map = details.as_object().ok_or_else(invalid)?.clone();
            details_map.insert("title".to_string(), Value::String(title.clone()));
            (
                format!("Replace {hostname} with {}.", json_string(&title)),
                Value::Object(details_map),
            )
        }
    };
    let mut file_system = Map::new();
    file_system.insert("read".to_string(), Value::Array(read));
    file_system.insert("write".to_string(), Value::Array(Vec::new()));
    let mut permissions = Map::new();
    permissions.insert("fileSystem".to_string(), Value::Object(file_system));
    permissions.insert("network".to_string(), Value::Bool(true));
    let mut out = Map::new();
    out.insert("reason".to_string(), Value::String(reason));
    out.insert("permissions".to_string(), Value::Object(permissions));
    out.insert("eventDetails".to_string(), event_details);
    Ok(Value::Object(out))
}

fn tool_response(success: bool, text: String) -> Value {
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(text));
    let mut response = Map::new();
    response.insert("success".to_string(), Value::Bool(success));
    response.insert(
        "contentItems".to_string(),
        Value::Array(vec![Value::Object(item)]),
    );
    Value::Object(response)
}

fn mutation_result_op(request: &Value) -> Result<Value, String> {
    let action = required_string(request, "action")?;
    let site_id = optional_string(request, "siteId")?;
    let site = request.get("site").filter(|value| !value.is_null());
    let event_details_input = request
        .get("eventDetails")
        .filter(|value| !value.is_null())
        .cloned();
    let (response, event_details) = if action == "delete" {
        let site_id = site_id.ok_or_else(invalid)?;
        let mut value = Map::new();
        value.insert("deleted".to_string(), Value::Bool(true));
        value.insert("siteId".to_string(), Value::String(site_id));
        let text = serde_json::to_string(&Value::Object(value)).map_err(|_| invalid())?;
        (
            tool_response(true, text),
            event_details_input.ok_or_else(invalid)?,
        )
    } else {
        let site_value = site.ok_or_else(invalid)?;
        let site_id = site_id_for(site_value, site_id.as_deref())?;
        let details = site_event_details_from_site(site_value, &site_id)?;
        if !is_valid_event_details(&details) {
            return Ok(error_result("Valid hosted site event details are required."));
        }
        let text = serde_json::to_string(site_value).map_err(|_| invalid())?;
        (tool_response(true, text), details)
    };
    let mut out = Map::new();
    out.insert("response".to_string(), response);
    out.insert("eventDetails".to_string(), event_details);
    Ok(Value::Object(out))
}

fn tool_failure_response_op(request: &Value) -> Result<Value, String> {
    let message = required_string(request, "message")?;
    let text = format!("{{\"error\":{}}}", json_string(&message));
    Ok(tool_response(false, text))
}

fn terminal_event_op(request: &Value) -> Result<Value, String> {
    let context = request.get("context").and_then(Value::as_object).ok_or_else(invalid)?;
    let params = context
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let agent_id = map_str(context, "agentId")?.to_string();
    let operation_id = map_str(context, "operationId")?.to_string();
    let action = map_str(context, "action")?.to_string();
    let turn_id = map_str(params, "turnId")?.to_string();
    let thread_id = required_string(request, "threadId")?;
    let status = required_string(request, "status")?;
    let created_at = required_string(request, "createdAt")?;
    let details = request.get("details").cloned().ok_or_else(invalid)?;
    if let Err(message) = event_item_type(&action, &status, &operation_id) {
        return Ok(error_result(message));
    }
    if !is_valid_event_details(&details) {
        return Ok(error_result("Valid hosted site event details are required."));
    }
    let marker_command_id = format!("hosted-site-event:{agent_id}:{operation_id}:{status}");
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(agent_id));
    out.insert("threadId".to_string(), Value::String(thread_id));
    out.insert("turnId".to_string(), Value::String(turn_id));
    out.insert("operationId".to_string(), Value::String(operation_id));
    out.insert("action".to_string(), Value::String(action));
    out.insert("status".to_string(), Value::String(status));
    out.insert("details".to_string(), details);
    out.insert(
        "markerCommandId".to_string(),
        Value::String(marker_command_id),
    );
    out.insert("createdAt".to_string(), Value::String(created_at));
    Ok(Value::Object(out))
}

fn terminal_event_context_op(request: &Value) -> Result<Value, String> {
    let event = request.get("event").ok_or_else(invalid)?;
    let event_map = event.as_object().ok_or_else(invalid)?;
    let agent_id = map_str(event_map, "agentId")?;
    let thread_id = map_str(event_map, "threadId")?;
    let turn_id = map_str(event_map, "turnId")?;
    let operation_id = map_str(event_map, "operationId")?;
    let action = map_str(event_map, "action")?;
    let details = event_map.get("details").cloned().ok_or_else(invalid)?;
    let tool = match action {
        "publish" => "publish_site",
        "replace" => "replace_site",
        _ => "delete_site",
    };
    let mut params = Map::new();
    params.insert(
        "threadId".to_string(),
        Value::String(thread_id.to_string()),
    );
    params.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    params.insert(
        "callId".to_string(),
        Value::String(operation_id.to_string()),
    );
    params.insert(
        "namespace".to_string(),
        Value::String("openbot".to_string()),
    );
    params.insert("tool".to_string(), Value::String(tool.to_string()));
    params.insert("arguments".to_string(), Value::Object(Map::new()));
    let mut context = Map::new();
    context.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    context.insert(
        "operationId".to_string(),
        Value::String(operation_id.to_string()),
    );
    context.insert("action".to_string(), Value::String(action.to_string()));
    context.insert("params".to_string(), Value::Object(params));
    context.insert("eventDetails".to_string(), details);
    Ok(Value::Object(context))
}

fn append_event_plan_op(request: &Value) -> Result<Value, String> {
    let context = request.get("context").and_then(Value::as_object).ok_or_else(invalid)?;
    let params = context
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let agent_id = map_str(context, "agentId")?.to_string();
    let operation_id = map_str(context, "operationId")?.to_string();
    let action = map_str(context, "action")?.to_string();
    let turn_id = map_str(params, "turnId")?.to_string();
    let thread_id = required_string(request, "threadId")?;
    let status = required_string(request, "status")?;
    let created_at = required_string(request, "createdAt")?;
    let details = request.get("details").cloned().ok_or_else(invalid)?;
    if !is_valid_event_details(&details) {
        return Ok(error_result("Valid hosted site event details are required."));
    }
    let item_type = match event_item_type(&action, &status, &operation_id) {
        Ok(value) => value,
        Err(message) => return Ok(error_result(message)),
    };
    let text = serde_json::to_string(&details).map_err(|_| invalid())?;
    let message_id = format!("hosted-site-event:{operation_id}:{status}");
    let command_id = format!("hosted-site-event:{agent_id}:{operation_id}:{status}");
    let event_type = format!("hosted-site.{action}-{status}");
    let mut message = Map::new();
    message.insert("id".to_string(), Value::String(message_id));
    message.insert("turnId".to_string(), Value::String(turn_id.clone()));
    message.insert(
        "author".to_string(),
        Value::String("system".to_string()),
    );
    message.insert(
        "source".to_string(),
        Value::String("system".to_string()),
    );
    message.insert("text".to_string(), Value::String(text));
    message.insert("createdAt".to_string(), Value::String(created_at.clone()));
    message.insert(
        "status".to_string(),
        Value::String("completed".to_string()),
    );
    message.insert("itemType".to_string(), Value::String(item_type));
    let message = Value::Object(message);
    let mut detail = Map::new();
    detail.insert("action".to_string(), Value::String(action.clone()));
    detail.insert("status".to_string(), Value::String(status.clone()));
    detail.insert(
        "operationId".to_string(),
        Value::String(operation_id.clone()),
    );
    detail.insert(
        "siteId".to_string(),
        details.get("siteId").cloned().unwrap_or(Value::Null),
    );
    let mut append = Map::new();
    append.insert("agentId".to_string(), Value::String(agent_id.clone()));
    append.insert("threadId".to_string(), Value::String(thread_id.clone()));
    append.insert("message".to_string(), message);
    append.insert("eventType".to_string(), Value::String(event_type));
    append.insert("commandId".to_string(), Value::String(command_id));
    append.insert("detail".to_string(), Value::Object(detail));
    let active_event = if status == "running" {
        let details_map = details.as_object().ok_or_else(invalid)?;
        let mut event = Map::new();
        event.insert("action".to_string(), Value::String(action));
        event.insert("status".to_string(), Value::String(status));
        event.insert(
            "operationId".to_string(),
            Value::String(operation_id),
        );
        for (key, value) in details_map {
            event.insert(key.clone(), value.clone());
        }
        let mut active = Map::new();
        active.insert("agentId".to_string(), Value::String(agent_id));
        active.insert("threadId".to_string(), Value::String(thread_id));
        active.insert("turnId".to_string(), Value::String(turn_id));
        active.insert("createdAt".to_string(), Value::String(created_at));
        active.insert("event".to_string(), Value::Object(event));
        Value::Object(active)
    } else {
        Value::Null
    };
    let mut out = Map::new();
    out.insert("append".to_string(), Value::Object(append));
    out.insert("activeEvent".to_string(), active_event);
    Ok(Value::Object(out))
}

fn reconcile_interrupted_op(request: &Value) -> Result<Value, String> {
    let mut pending: Vec<(String, String)> = Vec::new();
    if let Some(pending_events) = request.get("pendingEvents").and_then(Value::as_array) {
        for entry in pending_events {
            pending.push((
                entry
                    .get("agentId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                entry
                    .get("operationId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ));
        }
    }
    let mut contexts: Vec<Value> = Vec::new();
    if let Some(events) = request.get("events").and_then(Value::as_array) {
        for active in events {
            let agent_id = active
                .get("agentId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let event = active.get("event");
            let operation_id = event
                .and_then(|value| value.get("operationId"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let skip = pending.iter().any(|(pending_agent, pending_operation)| {
                pending_agent == &agent_id && pending_operation == &operation_id
            });
            if skip {
                continue;
            }
            let thread_id = active
                .get("threadId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let turn_id = match active.get("turnId") {
                Some(Value::String(text)) => text.clone(),
                _ => format!("hosted-site-{operation_id}"),
            };
            let action = event
                .and_then(|value| value.get("action"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let field = |key: &str| {
                event
                    .and_then(|value| value.get(key))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            let mut details = Map::new();
            details.insert("siteId".to_string(), field("siteId"));
            details.insert("title".to_string(), field("title"));
            details.insert("hostname".to_string(), field("hostname"));
            details.insert("url".to_string(), field("url"));
            let tool = match action.as_str() {
                "publish" => "publish_site",
                "replace" => "replace_site",
                _ => "delete_site",
            };
            let mut params = Map::new();
            params.insert("threadId".to_string(), Value::String(thread_id));
            params.insert("turnId".to_string(), Value::String(turn_id));
            params.insert("callId".to_string(), Value::String(operation_id.clone()));
            params.insert(
                "namespace".to_string(),
                Value::String("openbot".to_string()),
            );
            params.insert("tool".to_string(), Value::String(tool.to_string()));
            params.insert("arguments".to_string(), Value::Object(Map::new()));
            let mut context = Map::new();
            context.insert("agentId".to_string(), Value::String(agent_id));
            context.insert("operationId".to_string(), Value::String(operation_id));
            context.insert("action".to_string(), Value::String(action));
            context.insert("params".to_string(), Value::Object(params));
            context.insert("eventDetails".to_string(), Value::Object(details));
            contexts.push(Value::Object(context));
        }
    }
    let mut out = Map::new();
    out.insert("contexts".to_string(), Value::Array(contexts));
    Ok(Value::Object(out))
}

fn terminal_decision(record: &Map<String, Value>) -> Map<String, Value> {
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let durable_after = flag("recordOk") || flag("tryRecordOk");
    let mut out = Map::new();
    out.insert(
        "deletePending".to_string(),
        Value::Bool(flag("tryRecordOk")),
    );
    out.insert("deliver".to_string(), Value::Bool(durable_after));
    out
}

fn hse_op_flush_terminal_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Object(terminal_decision(&record)),
    );
    Ok(Value::Object(result))
}

fn coordinator_flush_decision_op(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    Ok(Value::Object(terminal_decision(&record)))
}

fn skip_flags_value(record: &Map<String, Value>) -> Vec<Value> {
    let mut pending: Vec<(String, String)> = Vec::new();
    if let Some(pairs) = record.get("pendingPairs").and_then(Value::as_array) {
        for pair in pairs {
            pending.push((
                pair.get("agentId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                pair.get("operationId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ));
        }
    }
    let mut skip_flags: Vec<Value> = Vec::new();
    if let Some(events) = record.get("events").and_then(Value::as_array) {
        for event in events {
            let agent_id = event.get("agentId").and_then(Value::as_str).unwrap_or("");
            let operation_id = event
                .get("operationId")
                .and_then(Value::as_str)
                .unwrap_or("");
            let skip = pending
                .iter()
                .any(|(pending_agent, pending_operation)| {
                    pending_agent == agent_id && pending_operation == operation_id
                });
            skip_flags.push(Value::Bool(skip));
        }
    }
    skip_flags
}

fn hse_op_reconcile_skip_flags(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "skipFlags".to_string(),
        Value::Array(skip_flags_value(&record)),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn coordinator_reconcile_skip_flags_op(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "skipFlags".to_string(),
        Value::Array(skip_flags_value(&record)),
    );
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "flushTerminalDecision" => hse_op_flush_terminal_decision(&request),
        "reconcileSkipFlags" => hse_op_reconcile_skip_flags(&request),
        "coordinatorFlushDecision" => coordinator_flush_decision_op(&request),
        "coordinatorReconcileSkipFlags" => coordinator_reconcile_skip_flags_op(&request),
        "parseSiteArguments" => parse_site_arguments_op(&request),
        "approvalDetails" => approval_details_op(&request),
        "mutationResult" => mutation_result_op(&request),
        "terminalEvent" => terminal_event_op(&request),
        "terminalEventContext" => terminal_event_context_op(&request),
        "appendEventPlan" => append_event_plan_op(&request),
        "reconcileInterrupted" => reconcile_interrupted_op(&request),
        "toolFailureResponse" => tool_failure_response_op(&request),
        "mutationTool" => mutation_tool_op(&request),
        "actionForTool" => action_for_tool_op(&request),
        "toolForAction" => tool_for_action_op(&request),
        "eventIds" => event_ids_op(&request),
        "eventDetails" => event_details_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_hosted_site_events_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_hosted_site_events_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
