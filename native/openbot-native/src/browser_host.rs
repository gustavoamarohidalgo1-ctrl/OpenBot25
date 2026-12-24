use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;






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

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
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
            let lowered = value.to_lowercase();
            let ok = !value.is_empty()
                && utf16_len(value) as u64 <= max_length
                && (lowered.starts_with("http://") || lowered.starts_with("https://"));
            nullable_result(if ok { Some(value.to_string()) } else { None })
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
            let bytes = text.as_bytes();
            let mut found: Option<f64> = None;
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
                        found = Some(if negative { -value } else { value });
                        break;
                    }
                }
                index += 1;
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, |value| serde_json::json!(value)),
            );
            Ok(Value::Object(result))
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
            let modern_level = field_str(&request, "modernLevel");
            let modern_message = field_str(&request, "modernMessage");
            let modern_source = field_str(&request, "modernSourceId");
            let mut message = Map::new();
            if matches!(modern_level, Some("info") | Some("warning") | Some("error") | Some("debug"))
                && modern_message.is_some()
                && modern_source.is_some()
            {
                message.insert("level".to_string(), Value::String(modern_level.unwrap_or("").to_string()));
                message.insert("message".to_string(), Value::String(modern_message.unwrap_or("").to_string()));
                message.insert("sourceId".to_string(), Value::String(modern_source.unwrap_or("").to_string()));
                let mut result = Map::new();
                result.insert("message".to_string(), Value::Object(message));
                return Ok(Value::Object(result));
            }
            let legacy_level = request.get("legacyLevel").and_then(Value::as_f64);
            let legacy_message = field_str(&request, "legacyMessage");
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
                    message.insert("level".to_string(), Value::String(level_name.to_string()));
                    message.insert("message".to_string(), Value::String(text.to_string()));
                    message.insert(
                        "sourceId".to_string(),
                        Value::String(field_str(&request, "legacySourceId").unwrap_or("").to_string()),
                    );
                    let mut result = Map::new();
                    result.insert("message".to_string(), Value::Object(message));
                    Ok(Value::Object(result))
                }
                _ => {
                    let mut result = Map::new();
                    result.insert("message".to_string(), Value::Null);
                    Ok(Value::Object(result))
                }
            }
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
pub unsafe extern "C" fn openbot_native_browser_host_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn to_public_tab_preserves_utf8_title() {
        let res = run(json!({
            "op": "toPublicTab",
            "id": "tab-1",
            "title": "Página en Español",
            "url": "https://ejemplo.es/ñ",
            "loading": false
        }))
        .unwrap();
        let raw = res["value"].as_str().unwrap();
        assert!(raw.contains("Página en Español"));
        assert!(raw.contains("https://ejemplo.es/ñ"));
    }
}
