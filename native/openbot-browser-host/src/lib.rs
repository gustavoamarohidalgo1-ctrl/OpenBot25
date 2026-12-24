use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

const PROXY_ERRORS: &[(&str, i64, &str)] = &[
    ("net::ERR_PROXY_CONNECTION_FAILED", -130, "unreachable"),
    ("net::ERR_SOCKS_CONNECTION_FAILED", -120, "unreachable"),
    ("net::ERR_TUNNEL_CONNECTION_FAILED", -111, "unreachable"),
    ("net::ERR_PROXY_AUTH_UNSUPPORTED", -115, "signIn"),
    ("net::ERR_PROXY_AUTH_REQUESTED", -127, "signIn"),
    ("net::ERR_PROXY_AUTH_REQUESTED_WITH_NO_CONNECTION", -134, "signIn"),
    ("net::ERR_PROXY_CERTIFICATE_INVALID", -136, "unreachable"),
    ("net::ERR_MANDATORY_PROXY_CONFIGURATION_FAILED", -131, "unreachable"),
];

const TEACH_MAX_STEPS: usize = 200;
const TEACH_MAX_DURATION_MS: f64 = 600_000.0;

fn menu_address_matches(value: &str, max_length: u64) -> bool {
    let lowered = value.to_lowercase();
    !value.is_empty()
        && utf16_len(value) as u64 <= max_length
        && (lowered.starts_with("http://") || lowered.starts_with("https://"))
}

fn chromium_error_code_value(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'(' {
            let mut cursor = index + 1;
            let negative = bytes.get(cursor) == Some(&b'-');
            if negative {
                cursor += 1;
            }
            let digits_start = cursor;
            while bytes.get(cursor).is_some_and(|byte| byte.is_ascii_digit()) {
                cursor += 1;
            }
            if cursor > digits_start && bytes.get(cursor) == Some(&b')') {
                let digits = std::str::from_utf8(&bytes[digits_start..cursor]).unwrap_or("");
                let value: f64 = digits.parse().unwrap_or(0.0);
                return Some(if negative { -value } else { value });
            }
        }
        index += 1;
    }
    None
}

fn extract_error_name(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index + 4 <= bytes.len() {
        if &bytes[index..index + 4] == b"ERR_" {
            let boundary =
                index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
            if boundary {
                let mut cursor = index + 4;
                while cursor < bytes.len()
                    && (bytes[cursor].is_ascii_uppercase() || bytes[cursor] == b'_')
                {
                    cursor += 1;
                }
                if cursor > index + 4 {
                    return Some(text[index..cursor].to_string());
                }
            }
        }
        index += 1;
    }
    None
}

fn proxy_kind_for_name(name: &str) -> Option<&'static str> {
    let wanted = format!("net::{name}");
    PROXY_ERRORS
        .iter()
        .find(|(entry, _, _)| *entry == wanted.as_str())
        .map(|(_, _, kind)| *kind)
}

fn proxy_kind_for_code(code: i64) -> Option<&'static str> {
    PROXY_ERRORS
        .iter()
        .find(|(_, entry, _)| *entry == code)
        .map(|(_, _, kind)| *kind)
}

fn proxy_error_in_text_kind(text: &str) -> Option<&'static str> {
    let kind = match extract_error_name(text) {
        Some(name) => proxy_kind_for_name(&name),
        None => chromium_error_code_value(text)
            .filter(|value| value.is_finite())
            .map(|value| value as i64)
            .and_then(proxy_kind_for_code),
    };
    kind.filter(|kind| *kind == "unreachable" || *kind == "signIn")
}

fn is_js_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

fn is_proxy_route(route: &str) -> bool {
    let trimmed = route.trim_matches(is_js_space);
    ["PROXY", "HTTPS", "SOCKS5", "SOCKS4", "SOCKS", "QUIC"]
        .iter()
        .any(|prefix| {
            trimmed.strip_prefix(prefix).is_some_and(|rest| {
                rest.chars().next().is_some_and(is_js_space)
            })
        })
}

fn read_console_message_value(
    modern_level: Option<&str>,
    modern_message: Option<&str>,
    modern_source_id: Option<&str>,
    legacy_level: Option<f64>,
    legacy_message: Option<&str>,
    legacy_source_id: Option<&str>,
) -> Value {
    if matches!(modern_level, Some("info") | Some("warning") | Some("error") | Some("debug"))
        && modern_message.is_some()
        && modern_source_id.is_some()
    {
        let mut message = Map::new();
        message.insert(
            "level".to_string(),
            Value::String(modern_level.unwrap_or("").to_string()),
        );
        message.insert(
            "message".to_string(),
            Value::String(modern_message.unwrap_or("").to_string()),
        );
        message.insert(
            "sourceId".to_string(),
            Value::String(modern_source_id.unwrap_or("").to_string()),
        );
        return Value::Object(message);
    }
    match (legacy_level, legacy_message) {
        (Some(level), Some(text)) => {
            let level_name = if level >= 3.0 {
                "error"
            } else if level == 2.0 {
                "warning"
            } else if level == 0.0 {
                "debug"
            } else {
                "info"
            };
            let mut message = Map::new();
            message.insert("level".to_string(), Value::String(level_name.to_string()));
            message.insert("message".to_string(), Value::String(text.to_string()));
            message.insert(
                "sourceId".to_string(),
                Value::String(legacy_source_id.unwrap_or("").to_string()),
            );
            Value::Object(message)
        }
        _ => Value::Null,
    }
}

fn read_console_message_from_args(args: &[Value]) -> Value {
    let modern = args.first().and_then(Value::as_object);
    let modern_level = modern.and_then(|record| record.get("level")).and_then(Value::as_str);
    let modern_message = modern.and_then(|record| record.get("message")).and_then(Value::as_str);
    let modern_source_id = modern
        .and_then(|record| record.get("sourceId"))
        .and_then(Value::as_str);
    let legacy_level = args.first().and_then(Value::as_f64);
    let legacy_message = args.get(1).and_then(Value::as_str);
    let legacy_source_id = args.get(3).and_then(Value::as_str);
    read_console_message_value(
        modern_level,
        modern_message,
        modern_source_id,
        legacy_level,
        legacy_message,
        legacy_source_id,
    )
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

fn bh_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(true));
    let _ = &mut result;
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn bh_op_url_carries_secret(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let url = record.get("url").and_then(Value::as_str).unwrap_or("");
    let secret = record.get("secret").and_then(Value::as_str).unwrap_or("");
    if url.contains(secret) {
        return bh_value_result(Value::Bool(true));
    }
    if let Some(decoded) = record.get("decodedUrl").and_then(Value::as_str)
        && decoded.contains(secret) {
        return bh_value_result(Value::Bool(true));
    }
    if let Some(values) = record.get("paramValues").and_then(Value::as_array)
        && values.iter().filter_map(Value::as_str).any(|value| value.contains(secret)) {
        return bh_value_result(Value::Bool(true));
    }
    bh_value_result(Value::Bool(false))
}

fn bh_op_url_value_is(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("canParse") != Some(&Value::Bool(true)) {
        return bh_value_result(Value::Bool(false));
    }
    let secret = record.get("secret").and_then(Value::as_str).unwrap_or("");
    let values = record.get("values").and_then(Value::as_array).cloned().unwrap_or_default();
    bh_value_result(Value::Bool(
        values.iter().filter_map(Value::as_str).any(|value| value == secret),
    ))
}

fn bh_op_sync_view(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("visible")
        || !flag("hasBounds")
        || !flag("hasTab")
        || flag("tabClosing")
        || flag("tabDestroyed")
        || (flag("secretSubmitted") && !flag("takeoverHas"))
        || !flag("hasTargetWindow")
        || flag("targetDestroyed")
    {
        "hide"
    } else if flag("attachedDiffers") {
        "mountNew"
    } else {
        "mount"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn bh_op_tool_tabs_assemble(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let this_chat = text_of("thisChat");
    let no_chat = text_of("noChat");
    let current_active = record.get("currentActiveTabId").and_then(Value::as_str);
    let other_chat_tabs = record.get("otherChatTabs").and_then(Value::as_f64).unwrap_or(0.0);
    let mut tabs: Vec<Value> = Vec::new();
    let mut include_other_note = false;
    if let Some(candidates) = record.get("candidates").and_then(Value::as_array) {
        for candidate in candidates {
            if candidate.get("canUse") != Some(&Value::Bool(true)) {
                continue;
            }
            let tab = candidate.get("tab").cloned().unwrap_or(Value::Null);
            let chat = tab.get("chat").and_then(Value::as_str).unwrap_or("");
            if chat != this_chat && chat != no_chat {
                include_other_note = true;
            }
            tabs.push(tab);
        }
    }
    let active_tab_id: Value = match current_active {
        Some(current) => {
            let present = tabs
                .iter()
                .any(|tab| tab.get("id").and_then(Value::as_str) == Some(current));
            if present {
                Value::String(current.to_string())
            } else {
                tabs.last()
                    .and_then(|tab| tab.get("id").and_then(Value::as_str))
                    .map(|text| Value::String(text.to_string()))
                    .unwrap_or(Value::Null)
            }
        }
        None => tabs
            .last()
            .and_then(|tab| tab.get("id").and_then(Value::as_str))
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    };
    let mut out = Map::new();
    out.insert("tabs".to_string(), Value::Array(tabs));
    out.insert("activeTabId".to_string(), active_tab_id);
    out.insert("otherChatTabs".to_string(), Value::from(other_chat_tabs));
    out.insert("includeOtherNote".to_string(), Value::Bool(include_other_note));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_origin_watcher(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let loading_count = record.get("loadingCount").and_then(Value::as_f64).unwrap_or(0.0);
    let unwatched_count = record.get("unwatchedCount").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert("finish".to_string(), Value::Bool(loading_count == 0.0));
    out.insert("watchNew".to_string(), Value::Bool(unwatched_count > 0.0));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_scripted_release(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let texts = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|text| text.to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let has_scripted = flag("hasScripted");
    let has_exposed = flag("hasExposed");
    let scripted = texts("scriptedOrigins");
    let exposed = texts("exposedOrigins");
    let tainted: std::collections::HashSet<String> = texts("taintedOrigins").into_iter().collect();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut purge_origins: Vec<Value> = Vec::new();
    for origin in scripted.iter().chain(exposed.iter()) {
        if seen.insert(origin.clone()) && tainted.contains(origin) {
            purge_origins.push(Value::String(origin.clone()));
        }
    }
    let mut remarks: Vec<Value> = Vec::new();
    if has_scripted
        && let Some(other_tabs) = record.get("otherTabs").and_then(Value::as_array) {
            for (tab_index, other) in other_tabs.iter().enumerate() {
                if other.get("isSelf") == Some(&Value::Bool(true)) {
                    continue;
                }
                let connected = other.get("connected") == Some(&Value::Bool(true));
                let frame_origins: std::collections::HashSet<String> = other
                    .get("frameOrigins")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|text| text.to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                for origin in &scripted {
                    if !frame_origins.contains(origin) {
                        continue;
                    }
                    let mut entry = Map::new();
                    entry.insert("tabIndex".to_string(), Value::from(tab_index));
                    entry.insert("origin".to_string(), Value::String(origin.clone()));
                    entry.insert(
                        "kind".to_string(),
                        Value::String(
                            if connected {
                                "scripted".to_string()
                            } else {
                                "worker".to_string()
                            },
                        ),
                    );
                    remarks.push(Value::Object(entry));
                }
            }
        }
    let mut out = Map::new();
    out.insert(
        "earlyReturn".to_string(),
        Value::Bool(!has_scripted && !has_exposed),
    );
    out.insert("purgeOrigins".to_string(), Value::Array(purge_origins));
    out.insert("remarks".to_string(), Value::Array(remarks));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_proxy_failure(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let proxy_kind = record.get("proxyKind").and_then(Value::as_str);
    let code = if !flag("proxyErrorFound") {
        "original"
    } else if !flag("proxyPresent") {
        if flag("computerSystem") {
            "systemProxy"
        } else {
            "original"
        }
    } else if proxy_kind == Some("computer") {
        if flag("exitAddress") {
            "computerLocalAddress"
        } else {
            "computerUnreachable"
        }
    } else if flag("reasonSignIn") {
        "signIn"
    } else {
        "unreachable"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_require_tool_tab(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("tabFound") && flag("closedUsable") {
        "throwPageClosed"
    } else if !flag("tabFound") || !flag("canUseTab") {
        "throwUnknown"
    } else if flag("secretPresent") && !flag("secretSkip") {
        "throwSecret"
    } else if flag("takeover") {
        "throwTakeover"
    } else if flag("heldByUser") {
        "throwHeld"
    } else if flag("dialogPresent") && !flag("dialogTool") {
        if flag("dialogOwned") {
            "throwDialogOwned"
        } else {
            "throwDialogPerson"
        }
    } else {
        "okReturn"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_hidden_bounds_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let width = record.get("validatedWidth").and_then(Value::as_f64).unwrap_or(0.0);
    let height = record.get("validatedHeight").and_then(Value::as_f64).unwrap_or(0.0);
    let min_width = record.get("minWidth").and_then(Value::as_f64).unwrap_or(0.0);
    let min_height = record.get("minHeight").and_then(Value::as_f64).unwrap_or(0.0);
    let use_bounds = flag("hasBounds")
        && flag("isMainWindow")
        && width >= min_width
        && height >= min_height;
    let mut out = Map::new();
    out.insert(
        "code".to_string(),
        Value::String(if use_bounds { "bounds" } else { "screen" }.to_string()),
    );
    out.insert("width".to_string(), Value::from(width));
    out.insert("height".to_string(), Value::from(height));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn site_visit_hostname(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?;
    let host = if let Some(stripped) = hostport.strip_prefix('[') {
        stripped.split(']').next()?
    } else {
        hostport.split(':').next()?
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn bh_op_site_visit_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let (hostname, url_valid, already_visited) = match record.get("url").and_then(Value::as_str) {
        Some(url) => {
            let parsed = site_visit_hostname(url);
            let visited = record.get("visitedHost").and_then(Value::as_str);
            (
                parsed.clone(),
                parsed.is_some(),
                visited.is_some() && visited == parsed.as_deref(),
            )
        }
        None => (
            record
                .get("hostname")
                .and_then(Value::as_str)
                .map(|text| text.to_string()),
            flag("urlValid"),
            flag("alreadyVisited"),
        ),
    };
    let proceed = !flag("noListeners") && url_valid && hostname.is_some() && !already_visited;
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    out.insert(
        "hostname".to_string(),
        hostname.map(Value::String).unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_background_window_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let blocked = !flag("usesBackground")
        || flag("windowDestroyed")
        || flag("destroying")
        || flag("darwinHidden");
    let background = record.get("background") == Some(&Value::Bool(true));
    let code = if blocked {
        "returnFalse"
    } else if background == flag("currentBackground") {
        "sameState"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert("background".to_string(), Value::Bool(background));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_record_page_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("recordsActive") && flag("placePresent") {
        "record"
    } else {
        "skip"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_mouse_press_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("isMouseDown") && flag("recordsActive") && flag("placePresent") {
        "record"
    } else {
        "skip"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_background_bounds_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("showsInBackground") {
        "tiny"
    } else if flag("win32NotMinimized") {
        "contentBounds"
    } else {
        "computed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bh_op_mount_view_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert(
        "syncBackground".to_string(),
        Value::Bool(flag("isMainWindow")),
    );
    out.insert(
        "code".to_string(),
        Value::String(if flag("sameWindow") { "sameWindow" } else { "move" }.to_string()),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn map_value(entries: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

fn json_string_result(value: &Value) -> Result<Value, String> {
    string_result(&value.to_string())
}

fn number_text(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn bh_op_secret_request_plan(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let digits = field_number(request, "digits").ok_or_else(invalid)?;
    let target_count = field_number(request, "targetCount").ok_or_else(invalid)?;
    let login_present = field_bool(request, "loginIdPresent");
    let submission_click = field_bool(request, "submissionClick");
    let submit_present = field_bool(request, "submitTargetPresent");
    let digit_fields = method == "password" && target_count > 2.0;
    let mut code = "ok";
    let mut message = String::new();
    if (method != "password" || digit_fields) && digits < 4.0 {
        code = "digitsRange";
    } else {
        let invalid_targets = if method == "password" {
            digit_fields && (!login_present || target_count != digits + 1.0)
        } else {
            target_count != 1.0 && target_count != digits
        };
        if invalid_targets || submission_click != submit_present {
            code = "targets";
            message = if submission_click && !submit_present {
                "Invalid authentication targets: submission=click needs submitTarget.".to_string()
            } else if !submission_click && submit_present {
                "Invalid authentication targets: submitTarget is only for submission=click.".to_string()
            } else if method == "password" {
                format!(
                    "Invalid authentication targets: method=password needs one field target, a password and its confirmation field, or, with loginId, the password field and then one code field or {} digit field targets.",
                    number_text(digits)
                )
            } else {
                format!(
                    "Invalid authentication targets: use one field target for the whole code, or {} digit field targets.",
                    number_text(digits)
                )
            };
        }
    }
    let request_digits = if method == "password" { 6.0 } else { digits };
    let password_single_field = method == "password" && target_count == 1.0;
    json_string_result(&map_value(vec![
        ("code", Value::String(code.to_string())),
        ("message", Value::String(message)),
        ("requestDigits", serde_json::json!(request_digits)),
        (
            "passwordSingleField",
            Value::Bool(password_single_field),
        ),
    ]))
}

fn bh_op_secret_form_plan(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let target_count = field_number(request, "targetCount").ok_or_else(invalid)?;
    let login_present = field_bool(request, "loginIdPresent");
    let hidden_fill = field_bool(request, "hiddenPasswordFill");
    let kinds = request
        .get("kinds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kind_flag = |index: usize, key: &str| {
        kinds
            .get(index)
            .and_then(|kind| kind.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let confirmation =
        method == "password" && target_count == 2.0 && kind_flag(1, "password");
    let with_code = method == "password" && target_count > 1.0 && !confirmation;
    let mut code = "ok";
    let mut message = "";
    if confirmation && !kind_flag(0, "password") {
        code = "confirmationNotPassword";
        message = "A password and its confirmation must both be password fields.";
    } else if with_code && !login_present {
        code = "withCodeNeedsLoginId";
        message = "A password and its confirmation must both be password fields. A form that also asks for the authenticator code needs loginId.";
    }
    let code_fields = if method == "password" {
        target_count - 1.0
    } else {
        target_count
    };
    let vault_fillable = hidden_fill
        || kinds.iter().enumerate().all(|(index, _)| {
            if method == "password" && (index == 0 || confirmation) {
                kind_flag(index, "password")
            } else {
                (method == "authenticator" || with_code) && kind_flag(index, "oneTimeCode")
            }
        });
    json_string_result(&map_value(vec![
        ("code", Value::String(code.to_string())),
        ("message", Value::String(message.to_string())),
        ("confirmation", Value::Bool(confirmation)),
        ("withCode", Value::Bool(with_code)),
        ("codeFields", serde_json::json!(code_fields)),
        ("vaultFillable", Value::Bool(vault_fillable)),
    ]))
}

fn bh_op_secret_submit_plan(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let digits = field_number(request, "digits").ok_or_else(invalid)?;
    let vault = field_bool(request, "vault");
    let code_present = field_bool(request, "codePresent");
    let with_code = field_bool(request, "withCode");
    let confirmation = field_bool(request, "confirmation");
    let code_fields = field_number(request, "codeFields").ok_or_else(invalid)?;
    let secret = field_str(request, "secret").unwrap_or("");
    let code = field_str(request, "code");
    let valid = |value: &str| -> bool {
        if vault && code_fields == 1.0 {
            let length = value.encode_utf16().count();
            (4..=12).contains(&length)
                && value.chars().all(|character| character.is_ascii_digit())
        } else {
            value.chars().all(|character| character.is_ascii_digit())
                && value.encode_utf16().count() as f64 == digits
        }
    };
    let invalid = (method != "password" && !valid(secret))
        || (with_code
            && (!vault || !code_present || !valid(code.unwrap_or(""))));
    let filled_code = if with_code { code } else { None };
    let spread = |value: &str| -> Vec<Value> {
        if code_fields == 1.0 {
            vec![Value::String(value.to_string())]
        } else {
            value
                .chars()
                .map(|character| Value::String(character.to_string()))
                .collect()
        }
    };
    let values: Vec<Value> = if method != "password" {
        spread(secret)
    } else if confirmation {
        vec![
            Value::String(secret.to_string()),
            Value::String(secret.to_string()),
        ]
    } else {
        let mut items = vec![Value::String(secret.to_string())];
        if let Some(filled) = filled_code {
            items.extend(spread(filled));
        }
        items
    };
    let secrets: Vec<Value> = if let Some(filled) = filled_code {
        vec![
            Value::String(secret.to_string()),
            Value::String(filled.to_string()),
        ]
    } else {
        vec![Value::String(secret.to_string())]
    };
    json_string_result(&map_value(vec![
        ("invalid", Value::Bool(invalid)),
        ("values", Value::Array(values)),
        ("secrets", Value::Array(secrets)),
    ]))
}

fn tab_plan_flag(tab: &Value, key: &str) -> bool {
    tab.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn tab_plan_number(tab: &Value, key: &str) -> f64 {
    tab.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn tab_plan_in_use(tab: &Value) -> bool {
    (tab_plan_flag(tab, "active") && tab_plan_flag(tab, "shown"))
        || tab_plan_flag(tab, "busy")
}

fn bh_op_tab_lifecycle_plan(request: &Value) -> Result<Value, String> {
    let mode = field_str(request, "mode").ok_or_else(invalid)?;
    let tabs = request
        .get("tabs")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let mut steps: Vec<Value> = Vec::new();
    match mode {
        "sweep" => {
            let now = field_number(request, "now").ok_or_else(invalid)?;
            let idle_ms = field_number(request, "idleMs").ok_or_else(invalid)?;
            let max_awake = field_number(request, "maxAwake").ok_or_else(invalid)?;
            let grace_ms = field_number(request, "graceMs").ok_or_else(invalid)?;
            let mut awake: Vec<usize> = Vec::new();
            for (index, tab) in tabs.iter().enumerate() {
                if tab_plan_flag(tab, "p") || !tab_plan_flag(tab, "rest") {
                    continue;
                }
                if tab_plan_in_use(tab) {
                    steps.push(map_value(vec![
                        ("index", serde_json::json!(index)),
                        ("action", Value::String("touch".to_string())),
                    ]));
                } else if tab_plan_flag(tab, "pop") {
                    continue;
                } else if now - tab_plan_number(tab, "lu") >= idle_ms {
                    steps.push(map_value(vec![
                        ("index", serde_json::json!(index)),
                        ("action", Value::String("sleep".to_string())),
                    ]));
                } else {
                    awake.push(index);
                }
            }
            awake.sort_by(|&left, &right| {
                let left_used = tab_plan_number(&tabs[left], "lu");
                let right_used = tab_plan_number(&tabs[right], "lu");
                right_used
                    .partial_cmp(&left_used)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let skip = if max_awake.is_finite() && max_awake > 0.0 {
                max_awake as usize
            } else {
                0
            };
            for &index in awake.iter().skip(skip) {
                if now - tab_plan_number(&tabs[index], "lu") >= grace_ms {
                    steps.push(map_value(vec![
                        ("index", serde_json::json!(index)),
                        ("action", Value::String("sleep".to_string())),
                    ]));
                }
            }
        }
        "release" => {
            let running: std::collections::HashSet<String> =
                string_list(request.get("runningThreadIds"))
                    .into_iter()
                    .collect();
            for (index, tab) in tabs.iter().enumerate() {
                if tab_plan_flag(tab, "p")
                    || tab.get("thr").and_then(Value::as_str).is_none()
                    || tab_plan_flag(tab, "pop")
                    || !tab_plan_flag(tab, "rest")
                    || tab_plan_in_use(tab)
                {
                    continue;
                }
                let owner = tab.get("thr").and_then(Value::as_str).unwrap_or("");
                if running.contains(owner)
                    || string_list(tab.get("sh"))
                        .iter()
                        .any(|thread_id| running.contains(thread_id))
                {
                    continue;
                }
                steps.push(map_value(vec![
                    ("index", serde_json::json!(index)),
                    ("action", Value::String("sleep".to_string())),
                ]));
            }
        }
        "throttle" => {
            let now = field_number(request, "now").ok_or_else(invalid)?;
            let freeze_ms = field_number(request, "freezeMs").ok_or_else(invalid)?;
            for (index, tab) in tabs.iter().enumerate() {
                if tab_plan_flag(tab, "cl")
                    || tab_plan_flag(tab, "x")
                    || tab_plan_flag(tab, "shown")
                    || tab_plan_flag(tab, "busy")
                {
                    continue;
                }
                let throttle = !tab_plan_flag(tab, "bt");
                let freeze = tab_plan_flag(tab, "freeze")
                    && now - tab_plan_number(tab, "lu") >= freeze_ms;
                if throttle || freeze {
                    steps.push(map_value(vec![
                        ("index", serde_json::json!(index)),
                        ("action", Value::String("update".to_string())),
                        ("throttle", Value::Bool(throttle)),
                        ("freeze", Value::Bool(freeze)),
                    ]));
                }
            }
        }
        _ => return Err(invalid()),
    }
    json_string_result(&map_value(vec![("steps", Value::Array(steps))]))
}

fn bh_op_hidden_bounds_plan(request: &Value) -> Result<Value, String> {
    let has_bounds = field_bool(request, "hasBounds");
    let is_main = field_bool(request, "isMainWindow");
    let width = field_number(request, "width").unwrap_or(0.0);
    let height = field_number(request, "height").unwrap_or(0.0);
    let zoom = field_number(request, "zoomFactor").unwrap_or(1.0);
    let screen_width = field_number(request, "screenWidth").unwrap_or(0.0);
    let screen_height = field_number(request, "screenHeight").unwrap_or(0.0);
    let min_width = field_number(request, "minWidth").unwrap_or(0.0);
    let min_height = field_number(request, "minHeight").unwrap_or(0.0);
    let toolbar = field_number(request, "toolbarHeight").unwrap_or(0.0);
    let dim_limit = field_number(request, "dimLimit").unwrap_or(16_384.0);
    if has_bounds && is_main {
        let scaled_width = width * zoom;
        let scaled_height = height * zoom;
        if scaled_width.is_finite() && scaled_height.is_finite() {
            let clamped_width = scaled_width.ceil().clamp(1.0, dim_limit);
            let clamped_height = scaled_height.ceil().clamp(1.0, dim_limit);
            if clamped_width >= min_width && clamped_height >= min_height {
                return json_string_result(&map_value(vec![
                    ("x", serde_json::json!(0.0)),
                    ("y", serde_json::json!(0.0)),
                    ("width", serde_json::json!(clamped_width)),
                    ("height", serde_json::json!(clamped_height)),
                ]));
            }
        }
    }
    let final_width = screen_width.max(min_width);
    let final_height = (screen_height - toolbar).max(min_height);
    json_string_result(&map_value(vec![
        ("x", serde_json::json!(0.0)),
        ("y", serde_json::json!(0.0)),
        ("width", serde_json::json!(final_width)),
        ("height", serde_json::json!(final_height)),
    ]))
}

fn bh_op_tool_tabs_note(request: &Value) -> Result<Value, String> {
    let other = field_number(request, "otherChatTabs").unwrap_or(0.0);
    let mut notes: Vec<String> = Vec::new();
    if field_bool(request, "includeOtherNote") {
        notes.push(
            field_str(request, "otherChatTabsNote")
                .unwrap_or("")
                .to_string(),
        );
    }
    if other != 0.0 {
        let single = other == 1.0;
        notes.push(format!(
            "{} more {} open in its other chats, and this chat cannot use {}. To give a tab to this chat, ask the user to type @ in the message box of this chat, select the tab under \"Browser tabs\", and send the message.",
            number_text(other),
            if single {
                "tab of this agent is"
            } else {
                "tabs of this agent are"
            },
            if single { "it" } else { "them" },
        ));
    }
    if notes.is_empty() {
        nullable_result(None)
    } else {
        nullable_result(Some(notes.join(" ")))
    }
}

fn bh_op_tab_chat_label(request: &Value) -> Result<Value, String> {
    let requester = field_str(request, "r").unwrap_or("");
    let tab_thread = request.get("t").and_then(Value::as_str);
    if tab_thread == Some(requester) {
        return string_result("this chat");
    }
    if tab_thread.is_none() {
        return string_result("none");
    }
    let tab_agent = request.get("a").and_then(Value::as_str);
    let owner_agent = request.get("oa").and_then(Value::as_str);
    if owner_agent.is_none() || owner_agent != tab_agent {
        return string_result("another conversation");
    }
    let title = request.get("tt").and_then(Value::as_str);
    let Some(title) = title else {
        return string_result("main chat");
    };
    let quoted = serde_json::to_string(title).unwrap_or_else(|_| "\"\"".to_string());
    let task = field_str(request, "ti").unwrap_or("");
    string_result(&format!("side thread {quoted} (taskId {task})"))
}

fn node_basename(name: &str) -> &str {
    let bytes = name.as_bytes();
    let separator = |byte: u8| byte == b'/' || (cfg!(windows) && byte == b'\\');
    let mut end = bytes.len();
    while end > 0 && separator(bytes[end - 1]) {
        end -= 1;
    }
    if end == 0 {
        return "";
    }
    let mut start = end;
    while start > 0 && !separator(bytes[start - 1]) {
        start -= 1;
    }
    &name[start..end]
}

fn sanitize_download_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for unit in name.encode_utf16() {
        if unit < 128 {
            let character = unit as u8 as char;
            if character.is_ascii_alphanumeric()
                || matches!(character, '.' | '_' | ' ' | '-')
            {
                out.push(character);
            } else {
                out.push('_');
            }
        } else {
            out.push('_');
        }
    }
    out
}

fn node_extname(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut start = 0usize;
    let mut start_dot: isize = -1;
    let mut end: isize = -1;
    let mut pre_dot_state: i32 = 0;
    let mut matched_slash = true;
    let mut index = bytes.len() as isize - 1;
    while index >= start as isize {
        let code = bytes[index as usize];
        let separator = code == b'/' || (cfg!(windows) && code == b'\\');
        if separator {
            if !matched_slash {
                start = (index + 1) as usize;
                break;
            }
            index -= 1;
            continue;
        }
        if end == -1 {
            matched_slash = false;
            end = index + 1;
        }
        if code == b'.' {
            if start_dot == -1 {
                start_dot = index;
            } else if pre_dot_state != 1 {
                pre_dot_state = 1;
            }
        } else if start_dot != -1 {
            pre_dot_state = -1;
        }
        index -= 1;
    }
    if start_dot == -1
        || end == -1
        || pre_dot_state == 0
        || (pre_dot_state == 1
            && start_dot == end - 1
            && start_dot == start as isize + 1)
    {
        String::new()
    } else {
        name[start_dot as usize..end as usize].to_string()
    }
}

fn bh_op_download_start_plan(request: &Value) -> Result<Value, String> {
    let active = field_number(request, "active").ok_or_else(invalid)?;
    let total = field_number(request, "total").ok_or_else(invalid)?;
    let max_active = field_number(request, "maxActive").ok_or_else(invalid)?;
    let max_bytes = field_number(request, "maxBytes").ok_or_else(invalid)?;
    if active >= max_active {
        return json_string_result(&map_value(vec![
            ("code", Value::String("active".to_string())),
            ("path", Value::String(String::new())),
        ]));
    }
    if total > max_bytes {
        return json_string_result(&map_value(vec![
            ("code", Value::String("tooLarge".to_string())),
            ("path", Value::String(String::new())),
        ]));
    }
    let root = field_str(request, "root").ok_or_else(invalid)?;
    let name = field_str(request, "name").unwrap_or("");
    let now = field_number(request, "now").unwrap_or(0.0);
    let safe = sanitize_download_name(node_basename(name));
    let chosen_name = if safe.is_empty() {
        format!("download-{}", now as i64)
    } else {
        safe
    };
    let extension = node_extname(&chosen_name);
    let stem = if extension.is_empty() {
        chosen_name.clone()
    } else {
        chosen_name[..chosen_name.len() - extension.len()].to_string()
    };
    let reserved: std::collections::HashSet<String> =
        string_list(request.get("reserved")).into_iter().collect();
    let mut suffix: u64 = 1;
    loop {
        let candidate_name = if suffix == 1 {
            chosen_name.clone()
        } else {
            format!("{stem} ({suffix}){extension}")
        };
        let candidate = std::path::Path::new(root)
            .join(&candidate_name)
            .to_string_lossy()
            .into_owned();
        if !reserved.contains(&candidate) && std::fs::metadata(&candidate).is_err() {
            return json_string_result(&map_value(vec![
                ("code", Value::String("start".to_string())),
                ("path", Value::String(candidate)),
            ]));
        }
        suffix += 1;
    }
}

fn bh_op_preview_crop_plan(request: &Value) -> Result<Value, String> {
    let width = field_number(request, "width").ok_or_else(invalid)?;
    let height = field_number(request, "height").ok_or_else(invalid)?;
    let target_aspect_ratio = 16.0 / 10.0;
    let mut crop_width = width;
    let mut crop_height = js_round(crop_width / target_aspect_ratio);
    if crop_height > height {
        crop_height = height;
        crop_width = js_round(crop_height * target_aspect_ratio);
    }
    let x = ((width - crop_width) / 2.0).floor().max(0.0);
    json_string_result(&map_value(vec![
        ("x", serde_json::json!(x)),
        ("width", serde_json::json!(crop_width)),
        ("height", serde_json::json!(crop_height)),
    ]))
}

fn bh_op_dialog_error(request: &Value) -> Result<Value, String> {
    let dialog_type = field_str(request, "type").unwrap_or("");
    let id = field_str(request, "id").unwrap_or("");
    let owned = field_bool(request, "owned");
    let message = match request.get("message") {
        Some(value) => serde_json::to_string(value).unwrap_or_else(|_| "null".to_string()),
        None => "undefined".to_string(),
    };
    let text = if owned {
        format!(
            "A {dialog_type} dialog is open in this tab: {message}. Answer it first with handle_dialog, dialogId {id}."
        )
    } else {
        format!(
            "A {dialog_type} dialog is open in this tab, and only a person can answer it: {message}. Ask the user to answer it, then try again."
        )
    };
    string_result(&text)
}

fn bh_op_tool_tab_usable(request: &Value) -> Result<Value, String> {
    let requester = field_str(request, "rt").unwrap_or("");
    let requester_agent = request.get("ra").and_then(Value::as_str);
    let tab_thread = request.get("tt").and_then(Value::as_str);
    let tab_agent = request.get("ta").and_then(Value::as_str);
    if tab_thread == Some(requester) {
        return bool_result(tab_agent.is_none() || tab_agent == requester_agent);
    }
    if tab_agent.is_none() || tab_agent != requester_agent {
        return bool_result(false);
    }
    if field_bool(request, "sh") {
        return bool_result(true);
    }
    let requester_chat_agent = request.get("rs").and_then(Value::as_str);
    if requester_chat_agent.is_none() || requester_chat_agent != requester_agent {
        return bool_result(false);
    }
    let owner_chat_agent = request.get("os").and_then(Value::as_str);
    let usable = tab_thread.is_none()
        || (owner_chat_agent.is_some() && owner_chat_agent == requester_agent);
    bool_result(usable)
}

fn bh_op_key_code(request: &Value) -> Result<Value, String> {
    let key = field_str(request, "key").unwrap_or("");
    let upper = if key == "ArrowLeft" {
        "Left".to_string()
    } else if key == "ArrowRight" {
        "Right".to_string()
    } else if utf16_len(key) == 1 {
        key.to_uppercase()
    } else {
        key.to_string()
    };
    string_result(&upper)
}

fn bh_op_capture_layout_plan(request: &Value) -> Result<Value, String> {
    let width = field_number(request, "width").ok_or_else(invalid)?;
    let height = field_number(request, "height").ok_or_else(invalid)?;
    let max_pixels = 4_194_304.0;
    let min_side = 64.0;
    let empty = width <= 0.0 || height <= 0.0;
    if empty {
        return json_string_result(&map_value(vec![
            ("empty", Value::Bool(true)),
            ("needsResize", Value::Bool(false)),
            ("fittedWidth", serde_json::json!(width)),
            ("fittedHeight", serde_json::json!(height)),
            ("minSide", serde_json::json!(min_side)),
            ("padWidth", serde_json::json!(width)),
            ("padHeight", serde_json::json!(height)),
            ("padUnchanged", Value::Bool(true)),
        ]));
    }
    let area = width * height;
    let scale = (max_pixels / area).sqrt();
    let needs_resize = area > max_pixels;
    let fitted_width = (width * scale).floor().max(1.0);
    let fitted_height = (height * scale).floor().max(1.0);
    let pad_width = width.max(min_side);
    let pad_height = height.max(min_side);
    json_string_result(&map_value(vec![
        ("empty", Value::Bool(false)),
        ("needsResize", Value::Bool(needs_resize)),
        ("fittedWidth", serde_json::json!(fitted_width)),
        ("fittedHeight", serde_json::json!(fitted_height)),
        ("minSide", serde_json::json!(min_side)),
        ("padWidth", serde_json::json!(pad_width)),
        ("padHeight", serde_json::json!(pad_height)),
        (
            "padUnchanged",
            Value::Bool(pad_width == width && pad_height == height),
        ),
    ]))
}

fn valid_cookie_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.split('.').all(|part| {
            !part.is_empty()
                && part.chars().all(|character| {
                    character.is_ascii_lowercase()
                        || character.is_ascii_digit()
                        || character == '_'
                        || character == '-'
                })
        })
}

fn sign_in_cookie_fits(cookie_domain: &str, host: &str) -> bool {
    let domain = cookie_domain
        .strip_prefix('.')
        .unwrap_or(cookie_domain)
        .to_lowercase();
    let page = host.to_lowercase();
    if !valid_cookie_domain(&domain) || page.is_empty() {
        return false;
    }
    domain == page
        || (domain.contains('.') && page.ends_with(&format!(".{domain}")))
        || domain.ends_with(&format!(".{page}"))
}

fn bh_op_sign_in_import_plan(request: &Value) -> Result<Value, String> {
    let valid = field_bool(request, "valid")
        && matches!(field_str(request, "protocol"), Some("https:" | "http:"));
    let hostname = field_str(request, "hostname").unwrap_or("");
    let origin = field_str(request, "origin").unwrap_or("");
    let session_expiration = field_number(request, "expiration");
    let mut details: Vec<Value> = Vec::new();
    let mut storage_script = Value::Null;
    if valid {
        if let Some(cookies) = request.get("cookies").and_then(Value::as_array) {
            for cookie in cookies {
                let domain = field_str(cookie, "domain").unwrap_or("");
                if !sign_in_cookie_fits(domain, hostname) {
                    continue;
                }
                let secure = field_bool(cookie, "secure");
                let cookie_path = field_str(cookie, "path").unwrap_or("");
                let domain_for_url = domain.strip_prefix('.').unwrap_or(domain);
                let url = format!(
                    "{}://{}{}",
                    if secure { "https" } else { "http" },
                    domain_for_url,
                    cookie_path
                );
                let expiration = cookie
                    .get("expirationDate")
                    .and_then(Value::as_f64)
                    .or(session_expiration);
                let mut entries: Vec<(&str, Value)> = vec![
                    ("url", Value::String(url)),
                    (
                        "name",
                        Value::String(field_str(cookie, "name").unwrap_or("").to_string()),
                    ),
                    (
                        "value",
                        Value::String(field_str(cookie, "value").unwrap_or("").to_string()),
                    ),
                ];
                if domain.starts_with('.') {
                    entries.push(("domain", Value::String(domain.to_string())));
                }
                entries.push(("path", Value::String(cookie_path.to_string())));
                entries.push(("secure", Value::Bool(secure)));
                entries.push(("httpOnly", Value::Bool(field_bool(cookie, "httpOnly"))));
                entries.push((
                    "sameSite",
                    Value::String(field_str(cookie, "sameSite").unwrap_or("").to_string()),
                ));
                if let Some(expiration) = expiration {
                    entries.push(("expirationDate", serde_json::json!(expiration)));
                }
                details.push(map_value(entries));
            }
        }
        if let Some(storage) = request.get("storage").filter(|value| value.is_object())
            && field_str(storage, "origin") == Some(origin)
            && let Some(storage_entries) = storage.get("entries").and_then(Value::as_array)
            && !storage_entries.is_empty()
        {
            let pairs: Vec<Value> = storage_entries
                .iter()
                .map(|entry| {
                    Value::Array(vec![
                        Value::String(field_str(entry, "name").unwrap_or("").to_string()),
                        Value::String(field_str(entry, "value").unwrap_or("").to_string()),
                    ])
                })
                .collect();
            let origin_json =
                serde_json::to_string(origin).unwrap_or_else(|_| "\"\"".to_string());
            let entries_json = serde_json::to_string(&Value::Array(pairs))
                .unwrap_or_else(|_| "[]".to_string());
            storage_script = Value::String(format!(
                "((origin, entries) => {{ if (location.origin !== origin) return 0; let set = 0; for (const [name, value] of entries) {{ try {{ localStorage.setItem(name, value); set += 1; }} catch {{}} }} return set; }})({origin_json}, {entries_json})"
            ));
        }
    }
    json_string_result(&map_value(vec![
        ("valid", Value::Bool(valid)),
        ("cookies", Value::Array(details)),
        ("storageScript", storage_script),
    ]))
}

fn bh_op_secret_failure_message(request: &Value) -> Result<Value, String> {
    let reason = if field_bool(request, "hasMessage") {
        let raw = field_str(request, "message").unwrap_or("");
        let trimmed = raw.trim_end_matches(|character: char| is_js_space(character));
        let without_dot = trimmed.strip_suffix('.').unwrap_or(trimmed);
        format!(" {without_dot}.")
    } else {
        String::new()
    };
    string_result(&format!(
        "Secure authentication is unavailable.{reason} Correct the request, or use browser takeover."
    ))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "secretRequestPlan" => bh_op_secret_request_plan(&request),
        "secretFormPlan" => bh_op_secret_form_plan(&request),
        "secretSubmitPlan" => bh_op_secret_submit_plan(&request),
        "tabLifecyclePlan" => bh_op_tab_lifecycle_plan(&request),
        "hiddenBoundsPlan" => bh_op_hidden_bounds_plan(&request),
        "toolTabsNote" => bh_op_tool_tabs_note(&request),
        "tabChatLabel" => bh_op_tab_chat_label(&request),
        "downloadStartPlan" => bh_op_download_start_plan(&request),
        "previewCropPlan" => bh_op_preview_crop_plan(&request),
        "dialogError" => bh_op_dialog_error(&request),
        "toolTabUsable" => bh_op_tool_tab_usable(&request),
        "keyCode" => bh_op_key_code(&request),
        "captureLayoutPlan" => bh_op_capture_layout_plan(&request),
        "signInImportPlan" => bh_op_sign_in_import_plan(&request),
        "secretFailureMessage" => bh_op_secret_failure_message(&request),
        "mountViewDecision" => bh_op_mount_view_decision(&request),
        "backgroundBoundsDecision" => bh_op_background_bounds_decision(&request),
        "mousePressDecision" => bh_op_mouse_press_decision(&request),
        "recordPageDecision" => bh_op_record_page_decision(&request),
        "siteVisitDecision" => bh_op_site_visit_decision(&request),
        "backgroundWindowGuard" => bh_op_background_window_guard(&request),
        "hiddenBoundsDecision" => bh_op_hidden_bounds_decision(&request),
        "requireToolTab" => bh_op_require_tool_tab(&request),
        "scriptedRelease" => bh_op_scripted_release(&request),
        "proxyFailure" => bh_op_proxy_failure(&request),
        "originWatcher" => bh_op_origin_watcher(&request),
        "toolTabsAssemble" => bh_op_tool_tabs_assemble(&request),
        "syncAttachedView" => bh_op_sync_view(&request),
        "urlCarriesSecret" => bh_op_url_carries_secret(&request),
        "urlValueIs" => bh_op_url_value_is(&request),
        "toPublicTab" => {
            let mut rendered = Map::new();
            let put = |rendered: &mut Map<String, Value>, key: &str, value: Value| {
                rendered.insert(key.to_string(), value);
            };
            put(&mut rendered, "id", request.get("id").cloned().unwrap_or(Value::Null));
            put(&mut rendered, "title", request.get("title").cloned().unwrap_or(Value::Null));
            put(&mut rendered, "url", request.get("url").cloned().unwrap_or(Value::Null));
            put(&mut rendered, "loading", request.get("loading").cloned().unwrap_or(Value::Bool(false)));
            put(&mut rendered, "ownerThreadId", request.get("ownerThreadId").cloned().unwrap_or(Value::Null));
            put(&mut rendered, "ownerAgentId", request.get("ownerAgentId").cloned().unwrap_or(Value::Null));
            put(&mut rendered, "environment", request.get("environment").cloned().unwrap_or(Value::Null));
            put(&mut rendered, "recording", request.get("recording").cloned().unwrap_or(Value::Bool(false)));
            put(
                &mut rendered,
                "diagnosticErrorCount",
                request.get("diagnosticErrorCount").cloned().unwrap_or(Value::from(0)),
            );
            put(&mut rendered, "canGoBack", request.get("canGoBack").cloned().unwrap_or(Value::Bool(false)));
            put(&mut rendered, "canGoForward", request.get("canGoForward").cloned().unwrap_or(Value::Bool(false)));
            if let Some(value) = request.get("openerTabId")
                && value.as_str().is_some_and(|text| !text.is_empty()) {
                    rendered.insert("openerTabId".to_string(), value.clone());
                }
            if let Some(value) = request.get("popupFailure")
                && !value.is_null() {
                    rendered.insert("popupFailure".to_string(), value.clone());
                }
            if let Some(value) = request.get("permissionRequest")
                && !value.is_null() {
                    rendered.insert("permissionRequest".to_string(), value.clone());
                }
            if let Some(value) = request.get("httpSignIn")
                && !value.is_null() {
                    rendered.insert("httpSignIn".to_string(), value.clone());
                }
            if let Some(value) = request.get("elementNotes")
                && !value.is_null() {
                    rendered.insert("elementNotes".to_string(), value.clone());
                }
            string_result(&Value::Object(rendered).to_string())
        }
        "viewFrameBox" => {
            let base_width = request.get("baseWidth").and_then(Value::as_f64).ok_or_else(invalid)?;
            let base_height = request.get("baseHeight").and_then(Value::as_f64).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_f64).ok_or_else(invalid)?;
            let max_pixels = request.get("maxPixels").and_then(Value::as_f64).ok_or_else(invalid)?;
            let asked_width = request.get("askedWidth").and_then(Value::as_f64);
            let asked_height = request.get("askedHeight").and_then(Value::as_f64);
            let (max_width, max_height) = match (asked_width, asked_height) {
                (Some(width), Some(height)) => {
                    let max_width = js_round(width).clamp(base_width, limit);
                    let tallest = (max_pixels / max_width).floor().max(base_height);
                    let max_height = js_round(height).max(base_height).min(tallest).min(limit);
                    (max_width, max_height)
                }
                _ => (base_width, base_height),
            };
            let mut result = Map::new();
            result.insert("maxWidth".to_string(), serde_json::json!(max_width));
            result.insert("maxHeight".to_string(), serde_json::json!(max_height));
            Ok(Value::Object(result))
        }
        "menuAddress" => {
            let value = field_str(&request, "value").unwrap_or("");
            let max_length = request.get("maxLength").and_then(Value::as_u64).ok_or_else(invalid)?;
            nullable_result(if menu_address_matches(value, max_length) {
                Some(value.to_string())
            } else {
                None
            })
        }
        "viewContextMenu" => {
            let items = request.get("items").and_then(Value::as_array).ok_or_else(invalid)?;
            let link_url = field_str(&request, "linkUrl").unwrap_or("");
            let src_url = field_str(&request, "srcUrl").unwrap_or("");
            let max_length = request.get("maxLength").and_then(Value::as_u64).ok_or_else(invalid)?;
            let link = menu_address_matches(link_url, max_length).then(|| link_url.to_string());
            let image = menu_address_matches(src_url, max_length).then(|| src_url.to_string());
            let kept: Vec<Value> = items
                .iter()
                .filter(|item| {
                    let name = item.as_str().unwrap_or("");
                    name != "separator"
                        && (name != "copy-link" || link.is_some())
                        && (name != "copy-image-address" || image.is_some())
                })
                .cloned()
                .collect();
            let mut result = Map::new();
            result.insert("items".to_string(), Value::Array(kept));
            result.insert(
                "link".to_string(),
                link.map_or(Value::Null, Value::String),
            );
            result.insert(
                "image".to_string(),
                image.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "contextMenuItems" => {
            let items = request.get("items").and_then(Value::as_array).ok_or_else(invalid)?;
            let has_link = field_bool(&request, "hasLink");
            let has_image = field_bool(&request, "hasImage");
            let kept: Vec<Value> = items
                .iter()
                .filter(|item| {
                    let name = item.as_str().unwrap_or("");
                    name != "separator"
                        && (name != "copy-link" || has_link)
                        && (name != "copy-image-address" || has_image)
                })
                .cloned()
                .collect();
            let mut result = Map::new();
            result.insert("items".to_string(), Value::Array(kept));
            Ok(Value::Object(result))
        }
        "chromiumErrorCode" => {
            let text = field_str(&request, "text").unwrap_or("");
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                chromium_error_code_value(text).map_or(Value::Null, |value| serde_json::json!(value)),
            );
            Ok(Value::Object(result))
        }
        "proxyErrorInText" => {
            let text = field_str(&request, "text").unwrap_or("");
            nullable_result(
                proxy_error_in_text_kind(text).map(str::to_string),
            )
        }
        "proxyNetError" => {
            let name = field_str(&request, "name").unwrap_or("");
            let kind = PROXY_ERRORS
                .iter()
                .find(|(entry, _, _)| *entry == name)
                .map(|(_, _, kind)| *kind);
            nullable_result(kind.map(str::to_string))
        }
        "isProxyRoute" => {
            let route = field_str(&request, "route").unwrap_or("");
            bool_result(is_proxy_route(route))
        }
        "emptyResponseError" => {
            let text = field_str(&request, "text").unwrap_or("");
            bool_result(chromium_error_code_value(text) == Some(-324.0))
        }
        "certificateLoadFailure" => {
            let text = field_str(&request, "text").unwrap_or("");
            bool_result(
                chromium_error_code_value(text)
                    .is_some_and(|value| value <= -200.0 && value > -300.0),
            )
        }
        "proxyErrorKind" => {
            let name = field_str(&request, "name");
            let code = request.get("code").and_then(Value::as_i64);
            let known_names = request
                .get("knownNames")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let known_codes = request
                .get("knownCodes")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let lookup_name = |wanted: &str| -> Option<String> {
                known_names.iter().find_map(|entry| {
                    let pair = entry.as_array()?;
                    if pair.len() == 2 && pair[0].as_str() == Some(wanted) {
                        pair[1].as_str().map(str::to_string)
                    } else {
                        None
                    }
                })
            };
            let picked = match name {
                Some(name) => lookup_name(&format!("net::{name}")),
                None => code.and_then(|code| {
                    known_codes.iter().find_map(|entry| {
                        let pair = entry.as_array()?;
                        if pair.len() == 2 && pair[0].as_i64() == Some(code) {
                            pair[1].as_str().map(str::to_string)
                        } else {
                            None
                        }
                    })
                }),
            };
            nullable_result(picked)
        }
        "certificateCode" => {
            let code = request.get("code").and_then(Value::as_f64);
            bool_result(code.is_some_and(|value| value <= -200.0 && value > -300.0))
        }
        "proxyRules" => {
            let scheme = field_str(&request, "scheme").ok_or_else(invalid)?;
            let host = field_str(&request, "host").ok_or_else(invalid)?;
            let port = field_str(&request, "portText").ok_or_else(invalid)?;
            string_result(&format!("{scheme}://{host}:{port}"))
        }
        "safeDecode" => {
            let value = field_str(&request, "value").ok_or_else(invalid)?;
            string_result(&safe_decode(value))
        }
        "sameUserControlHolder" => {
            let left_kind = field_str(&request, "leftKind").unwrap_or("");
            let right_kind = field_str(&request, "rightKind").unwrap_or("");
            let value = if left_kind == "local" || right_kind == "local" {
                left_kind == right_kind
            } else {
                field_str(&request, "leftSessionId") == field_str(&request, "rightSessionId")
                    && field_str(&request, "leftMemberId") == field_str(&request, "rightMemberId")
                    && field_str(&request, "leftSessionId").is_some()
            };
            bool_result(value)
        }
        "drivenByAgent" => {
            let tab_id = field_str(&request, "tabId").unwrap_or("");
            let owner_thread_id = field_str(&request, "ownerThreadId");
            let sessions = request.get("sessions").and_then(Value::as_array).ok_or_else(invalid)?;
            let value = sessions.iter().any(|session| {
                session.get("tabId").and_then(Value::as_str) == Some(tab_id)
                    || (session.get("tabId").is_none_or(Value::is_null)
                        && owner_thread_id.is_some()
                        && session.get("threadId").and_then(Value::as_str) == owner_thread_id)
            });
            bool_result(value)
        }
        "validateBounds" => {
            let x = request.get("x").and_then(Value::as_f64).ok_or_else(invalid)?;
            let y = request.get("y").and_then(Value::as_f64).ok_or_else(invalid)?;
            let width = request.get("width").and_then(Value::as_f64).ok_or_else(invalid)?;
            let height = request.get("height").and_then(Value::as_f64).ok_or_else(invalid)?;
            let coord_limit = request.get("coordLimit").and_then(Value::as_f64).ok_or_else(invalid)?;
            let dim_limit = request.get("dimLimit").and_then(Value::as_f64).ok_or_else(invalid)?;
            if ![x, y, width, height].iter().all(|value| value.is_finite()) {
                let mut result = Map::new();
                result.insert("valid".to_string(), Value::Bool(false));
                return Ok(Value::Object(result));
            }
            let clamp_floor = |value: f64, min: f64, max: f64| value.floor().clamp(min, max);
            let clamp_ceil = |value: f64, min: f64, max: f64| value.ceil().clamp(min, max);
            let mut bounds = Map::new();
            bounds.insert("x".to_string(), serde_json::json!(clamp_floor(x, 0.0, coord_limit)));
            bounds.insert("y".to_string(), serde_json::json!(clamp_floor(y, 0.0, coord_limit)));
            bounds.insert("width".to_string(), serde_json::json!(clamp_ceil(width, 1.0, dim_limit)));
            bounds.insert("height".to_string(), serde_json::json!(clamp_ceil(height, 1.0, dim_limit)));
            let mut result = Map::new();
            result.insert("valid".to_string(), Value::Bool(true));
            result.insert("bounds".to_string(), Value::Object(bounds));
            Ok(Value::Object(result))
        }
        "approximateSite" => {
            let hostname = field_str(&request, "hostname").unwrap_or("");
            let is_ip = field_bool(&request, "isIp");
            let value = if is_ip {
                hostname.to_string()
            } else {
                let parts: Vec<&str> = hostname.split('.').collect();
                let start = parts.len().saturating_sub(2);
                parts[start..].join(".")
            };
            string_result(&value)
        }
        "readConsoleMessage" => {
            let message = read_console_message_value(
                field_str(&request, "modernLevel"),
                field_str(&request, "modernMessage"),
                field_str(&request, "modernSourceId"),
                request.get("legacyLevel").and_then(Value::as_f64),
                field_str(&request, "legacyMessage"),
                field_str(&request, "legacySourceId"),
            );
            let mut result = Map::new();
            result.insert("message".to_string(), message);
            Ok(Value::Object(result))
        }
        "readConsoleMessageFromArgs" => {
            let args = request
                .get("args")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut result = Map::new();
            result.insert("message".to_string(), read_console_message_from_args(&args));
            Ok(Value::Object(result))
        }
        "teachStepUpdate" => {
            let blocked = field_bool(&request, "blocked");
            let step_count = request.get("stepCount").and_then(Value::as_u64).unwrap_or(0) as usize;
            let elapsed_ms = request.get("elapsedMs").and_then(Value::as_f64).unwrap_or(0.0);
            let step = request.get("step").cloned().unwrap_or(Value::Null);
            let last = request.get("last").cloned().unwrap_or(Value::Null);
            let action = if blocked
                || step_count >= TEACH_MAX_STEPS
                || elapsed_ms > TEACH_MAX_DURATION_MS
            {
                "ignore"
            } else if field_str(&step, "kind") == Some("page")
                && field_str(&last, "kind") == Some("page")
                && field_str(&step, "host") == field_str(&last, "host")
                && field_str(&step, "path") == field_str(&last, "path")
            {
                if step.get("title").is_some() {
                    "replace"
                } else {
                    "keep"
                }
            } else {
                "push"
            };
            string_result(action)
        }
        "captureScale" => {
            let width = request.get("width").and_then(Value::as_f64).ok_or_else(invalid)?;
            let height = request.get("height").and_then(Value::as_f64).ok_or_else(invalid)?;
            let max_pixels = request.get("maxPixels").and_then(Value::as_f64).ok_or_else(invalid)?;
            let area = width * height;
            let scale = (max_pixels / area).sqrt();
            let needs_resize = area > max_pixels;
            let fitted_width = (width * scale).floor().max(1.0);
            let fitted_height = (height * scale).floor().max(1.0);
            let mut result = Map::new();
            result.insert("needsResize".to_string(), Value::Bool(needs_resize));
            result.insert("fittedWidth".to_string(), serde_json::json!(fitted_width));
            result.insert("fittedHeight".to_string(), serde_json::json!(fitted_height));
            Ok(Value::Object(result))
        }
        "paddedSize" => {
            let width = request.get("width").and_then(Value::as_f64).ok_or_else(invalid)?;
            let height = request.get("height").and_then(Value::as_f64).ok_or_else(invalid)?;
            let min_side = request.get("minSide").and_then(Value::as_f64).ok_or_else(invalid)?;
            let padded_width = width.max(min_side);
            let padded_height = height.max(min_side);
            let mut result = Map::new();
            result.insert("width".to_string(), serde_json::json!(padded_width));
            result.insert("height".to_string(), serde_json::json!(padded_height));
            result.insert(
                "unchanged".to_string(),
                Value::Bool(padded_width == width && padded_height == height),
            );
            Ok(Value::Object(result))
        }
        "signInEnded" => {
            bool_result(field_bool(&request, "submitted") && !field_bool(&request, "running"))
        }
        "navigateHistoryOffset" => {
            let direction = field_str(&request, "direction").unwrap_or("");
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::from(if direction == "back" { -1 } else { 1 }),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

fn safe_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return value.to_string();
            }
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            let Ok(byte) = u8::from_str_radix(hex, 16) else {
                return value.to_string();
            };
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    match String::from_utf8(out) {
        Ok(decoded) => decoded,
        Err(_) => value.to_string(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_host_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_host_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
