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

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nk_valid_key(key: &str) -> bool {
    let length = key.chars().map(|ch| ch.len_utf16()).sum::<usize>();
    if length == 0 || length > 20 {
        return false;
    }
    key.chars().all(|ch| {
        ch.is_alphanumeric()
            || ch == '_'
            || matches!(ch, '-' | '.' | ',' | '/' | ';' | '=' | '\'' | '[' | ']' | '`')
    })
}

fn normalize_key_op(request: &Value) -> Result<Value, String> {
    let key = request.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    let mut rendered = Map::new();
    if let Some(alias) = request.get("alias").and_then(Value::as_array) {
        let entry = |index: usize| -> Option<Value> { alias.get(index).cloned().filter(|value| !value.is_null()) };
        if let Some(text) = entry(3) {
            rendered.insert("text".to_string(), text);
        }
        rendered.insert("key".to_string(), entry(0).unwrap_or(Value::Null));
        rendered.insert("code".to_string(), entry(1).unwrap_or(Value::Null));
        if let Some(code) = entry(2) {
            rendered.insert("windowsVirtualKeyCode".to_string(), code);
        }
        if let Some(native_code) = request.get("nativeVirtualKeyCode").filter(|value| !value.is_null()) {
            rendered.insert("nativeVirtualKeyCode".to_string(), native_code.clone());
        }
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(Value::Object(rendered).to_string()));
        return Ok(Value::Object(out));
    }
    if !nk_valid_key(&key) {
        return Err("invalidRequest".to_string());
    }
    let length_one = key.chars().count() == 1;
    let upper = if key.len() == 1 { key.to_uppercase() } else { key.clone() };
    let code = if length_one && key.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic()) {
        format!("Key{upper}")
    } else {
        upper
    };
    rendered.insert("key".to_string(), Value::String(key));
    rendered.insert("code".to_string(), Value::String(code));
    if let Some(us_key) = request.get("usKeyCode").filter(|value| !value.is_null()) {
        rendered.insert("windowsVirtualKeyCode".to_string(), us_key.clone());
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(Value::Object(rendered).to_string()));
    Ok(Value::Object(out))
}

fn bc_op_control_identity(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let slice500 = |text: &str| -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16_lossy(&units[..500.min(units.len())]).to_string()
    };
    let fallback = text_of("fallbackRole");
    let (role, name) = if flag("axUsable") {
        let ax_role = text_of("axRoleLower");
        let role = if ax_role.is_empty() { fallback.clone() } else { ax_role };
        (role, slice500(&text_of("axName")))
    } else {
        let value = if flag("localIsInput") && flag("roleIsButton") {
            let primary = text_of("attrValue");
            if !primary.is_empty() {
                primary
            } else {
                text_of("attrAlt")
            }
        } else {
            String::new()
        };
        let mut chosen = String::new();
        for candidate in [
            text_of("ariaLabel"),
            text_of("visibleText"),
            value,
            text_of("placeholder"),
            text_of("title"),
        ] {
            if !candidate.is_empty() {
                chosen = candidate;
                break;
            }
        }
        (fallback, slice500(&chosen))
    };
    let mut out = Map::new();
    out.insert("role".to_string(), Value::String(role));
    out.insert("name".to_string(), Value::String(name));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn slice_utf16(text: &str, count: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(count).collect();
    String::from_utf16_lossy(&units)
}

fn snapshot_plan(source: &str, limit: usize) -> Option<[usize; 4]> {
    let fields: Map<String, Value> = serde_json::from_str(source).ok()?;
    let mut bytes = source.len();
    let mut truncated = fields.get("truncated")?.as_bool()?;
    let text_value = fields.get("text")?;
    let text = text_value.as_str()?;
    let raw_text_len = serde_json::to_string(text_value).ok()?.len();
    let mut units = text.encode_utf16().count();
    if bytes > limit && units > 0 {
        units = units.saturating_sub(bytes - limit);
        let prefix = slice_utf16(text, units);
        bytes = bytes - raw_text_len + serde_json::to_string(&prefix).ok()?.len();
        bytes -= usize::from(!truncated);
        truncated = true;
    }
    let mut plan = [units, 0, 0, 0];
    for (index, name) in ["elements", "diagnostics", "actions"].iter().enumerate() {
        let entries = fields.get(*name)?.as_array()?;
        let mut kept = entries.len();
        while bytes > limit && kept > 0 {
            let entry = if index == 0 {
                if !truncated {
                    bytes -= 1;
                    truncated = true;
                }
                &entries[kept - 1]
            } else {
                &entries[entries.len() - kept]
            };
            bytes = bytes.checked_sub(serde_json::to_string(entry).ok()?.len() + usize::from(kept > 1))?;
            kept -= 1;
        }
        plan[index + 1] = if index == 0 {
            kept
        } else {
            entries.len() - kept
        };
    }
    (bytes <= limit).then_some(plan)
}

fn bound_serialized(request: &Value) -> Result<Value, String> {
    let mut snapshot = request
        .get("snapshot")
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let Some(mut object) = snapshot.as_object().cloned() else {
        return string_result(&snapshot.to_string());
    };
    let limit = request
        .get("limit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let serialized = serde_json::to_string(&Value::Object(object.clone()))
        .map_err(|_| "invalidRequest".to_string())?;
    let mut bytes = serialized.len();
    if bytes <= limit {
        return string_result(&serialized);
    }
    let use_plan = request.get("usePlan").and_then(Value::as_bool) == Some(true);
    if use_plan {
        if let Some(plan) = snapshot_plan(&serialized, limit) {
            let [text_units, elements_kept, diagnostics_drop, actions_drop] = plan;
            let text = object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if text_units < text.encode_utf16().count() {
                object.insert("truncated".to_string(), Value::Bool(true));
                object.insert(
                    "text".to_string(),
                    Value::String(slice_utf16(&text, text_units)),
                );
            }
            let elements_len = object
                .get("elements")
                .and_then(Value::as_array)
                .map(|elements| elements.len())
                .unwrap_or(0);
            if elements_kept < elements_len {
                object.insert("truncated".to_string(), Value::Bool(true));
                if let Some(elements) = object.get_mut("elements").and_then(Value::as_array_mut) {
                    elements.truncate(elements_kept);
                }
            }
            if diagnostics_drop > 0 {
                if let Some(diagnostics) = object.get_mut("diagnostics").and_then(Value::as_array_mut) {
                    let drop = diagnostics_drop.min(diagnostics.len());
                    diagnostics.drain(0..drop);
                }
            }
            if actions_drop > 0 {
                if let Some(actions) = object.get_mut("actions").and_then(Value::as_array_mut) {
                    let drop = actions_drop.min(actions.len());
                    actions.drain(0..drop);
                }
            }
            bytes = serde_json::to_string(&Value::Object(object.clone()))
                .map_err(|_| "invalidRequest".to_string())?
                .len();
        }
    }
    while bytes > limit {
        let text_len = object
            .get("text")
            .and_then(Value::as_str)
            .map(|text| text.encode_utf16().count())
            .unwrap_or(0);
        let has = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(|entries| !entries.is_empty())
        };
        if text_len > 0 {
            object.insert("truncated".to_string(), Value::Bool(true));
            let excess = bytes - limit;
            let text = object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let new_length = text_len.saturating_sub(excess.max(1));
            object.insert("text".to_string(), Value::String(slice_utf16(&text, new_length)));
        } else if has("elements") {
            if let Some(elements) = object.get_mut("elements").and_then(Value::as_array_mut) {
                elements.pop();
            }
            object.insert("truncated".to_string(), Value::Bool(true));
        } else if has("diagnostics") {
            if let Some(diagnostics) = object.get_mut("diagnostics").and_then(Value::as_array_mut) {
                diagnostics.remove(0);
            }
        } else if has("actions") {
            if let Some(actions) = object.get_mut("actions").and_then(Value::as_array_mut) {
                actions.remove(0);
            }
        } else {
            return string_result("\u{1}exceeds");
        }
        bytes = serde_json::to_string(&Value::Object(object.clone()))
            .map_err(|_| "invalidRequest".to_string())?
            .len();
    }
    snapshot = Value::Object(object);
    string_result(&snapshot.to_string())
}


fn js_number_string(number: &serde_json::Number) -> Result<String, String> {
    if let Some(value) = number.as_u64() {
        if value > 9_007_199_254_740_991 {
            return Err("invalidRequest".to_string());
        }
        return Ok(value.to_string());
    }
    if let Some(value) = number.as_i64() {
        let magnitude = value.checked_abs().ok_or_else(|| "invalidRequest".to_string())?;
        if magnitude > 9_007_199_254_740_991 {
            return Err("invalidRequest".to_string());
        }
        return Ok(value.to_string());
    }
    let value = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
    if !value.is_finite() {
        return Err("invalidRequest".to_string());
    }
    if value == 0.0 {
        return Ok("0".to_string());
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return Ok(format!("{value:.0}"));
    }
    let text = serde_json::Number::from_f64(value)
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    if let Some((mantissa, exponent)) = text.split_once('e') {
        let exponent: i64 = exponent.parse().map_err(|_| "invalidRequest".to_string())?;
        let sign = if exponent >= 0 { "+" } else { "" };
        Ok(format!("{mantissa}e{sign}{exponent}"))
    } else {
        Ok(text)
    }
}

fn ax_value_text(value: Option<&Value>) -> Result<String, String> {
    let inner = value.and_then(Value::as_object).and_then(|record| record.get("value"));
    match inner {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Bool(flag)) => Ok(flag.to_string()),
        Some(Value::Number(number)) => js_number_string(number),
        _ => Ok(String::new()),
    }
}

fn control_identity_build(request: &Value) -> Result<Value, String> {
    let node = request.get("node").and_then(Value::as_object).cloned().unwrap_or_default();
    let ax = request.get("ax").and_then(Value::as_object).cloned();
    let text_of = |record: &Map<String, Value>, key: &str| {
        record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let tag = {
        let local = text_of(&node, "localName");
        let chosen = if !local.is_empty() { local } else { text_of(&node, "nodeName") };
        chosen.to_lowercase()
    };
    let mut attributes: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(Value::Array(raw)) = node.get("attributes") {
        let strings: Vec<&str> = raw.iter().filter_map(Value::as_str).collect();
        let mut index = 0usize;
        while index + 1 < strings.len() {
            attributes.insert(strings[index].to_lowercase(), strings[index + 1].to_string());
            index += 2;
        }
    }
    let role_token = attributes
        .get("role")
        .map(|role| {
            role.trim()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_lowercase()
        })
        .unwrap_or_default();
    let fallback_role = if !role_token.is_empty() && role_token != "none" && role_token != "presentation" {
        role_token.clone()
    } else if tag == "button" || tag == "summary" {
        "button".to_string()
    } else if tag == "a" {
        "link".to_string()
    } else if tag == "select" {
        if attributes.contains_key("multiple") {
            "listbox".to_string()
        } else {
            "combobox".to_string()
        }
    } else if tag == "textarea" || attributes.contains_key("contenteditable") {
        "textbox".to_string()
    } else if tag != "input" {
        String::new()
    } else {
        match attributes.get("type").map(|text| text.as_str()) {
            Some("checkbox") => "checkbox".to_string(),
            Some("radio") => "radio".to_string(),
            Some("range") => "slider".to_string(),
            Some("number") => "spinbutton".to_string(),
            Some("button" | "submit" | "reset" | "image") => "button".to_string(),
            _ => "textbox".to_string(),
        }
    };
    let ax_usable = ax.as_ref().is_some_and(|entry| entry.get("ignored") != Some(&Value::Bool(true)));
    let ax_role_lower = if ax_usable {
        ax_value_text(ax.as_ref().and_then(|entry| entry.get("role")))?.to_lowercase()
    } else {
        String::new()
    };
    let ax_name = if ax_usable {
        slice_utf16(&ax_value_text(ax.as_ref().and_then(|entry| entry.get("name")))?, 500)
    } else {
        String::new()
    };
    let attr = |key: &str| attributes.get(key).cloned().unwrap_or_default();
    let mut input = Map::new();
    input.insert("axUsable".to_string(), Value::Bool(ax_usable));
    input.insert("axRoleLower".to_string(), Value::String(ax_role_lower));
    input.insert("fallbackRole".to_string(), Value::String(fallback_role.clone()));
    input.insert("axName".to_string(), Value::String(ax_name));
    input.insert(
        "localIsInput".to_string(),
        Value::Bool(text_of(&node, "localName") == "input"),
    );
    input.insert("roleIsButton".to_string(), Value::Bool(fallback_role == "button"));
    input.insert("attrValue".to_string(), Value::String(attr("value")));
    input.insert("attrAlt".to_string(), Value::String(attr("alt")));
    input.insert("ariaLabel".to_string(), Value::String(attr("aria-label")));
    input.insert(
        "visibleText".to_string(),
        request.get("visibleText").cloned().unwrap_or(Value::Null),
    );
    input.insert("placeholder".to_string(), Value::String(attr("placeholder")));
    input.insert("title".to_string(), Value::String(attr("title")));
    bc_op_control_identity(&Value::Object(input))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "controlIdentityBuild" => control_identity_build(&request),
        "controlIdentity" => bc_op_control_identity(&request),
        "normalizeKey" => normalize_key_op(&request),
        "semanticAxMatches" => {
            let frames = request.get("frames").and_then(Value::as_array).cloned().unwrap_or_default();
            let capture = request.get("capture").and_then(Value::as_object).cloned().unwrap_or_default();
            let target = request.get("target").cloned().unwrap_or(Value::Null);
            let allow_non_actionable = request.get("allowNonActionableRole").and_then(Value::as_bool) == Some(true);
            let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(5).max(0) as usize;
            let actionable_roles: Vec<String> = request
                .get("actionableRoles")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let ax_text = |value: Option<&Value>| -> String {
                match value {
                    Some(Value::String(text)) => text.clone(),
                    Some(Value::Bool(flag)) => flag.to_string(),
                    Some(Value::Number(number)) => number.to_string(),
                    Some(other) => match other.as_object().and_then(|record| record.get("value")) {
                        Some(Value::String(text)) => text.clone(),
                        Some(Value::Bool(flag)) => flag.to_string(),
                        Some(Value::Number(number)) => number.to_string(),
                        _ => String::new(),
                    },
                    None => String::new(),
                }
            };
            let slice500 = |text: &str| -> String {
                let units: Vec<u16> = text.encode_utf16().take(500).collect();
                String::from_utf16_lossy(&units)
            };
            let trim_lower = |text: &str| -> String {
                text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
                    .to_lowercase()
            };
            let text_matches = |actual: &str, expected: &str, exact: bool| -> bool {
                let left = trim_lower(actual);
                let right = trim_lower(expected);
                if exact {
                    left == right
                } else {
                    left.contains(&right)
                }
            };
            let target_kind = field_str(&target, "kind").unwrap_or("").to_string();
            let target_exact = target.get("exact").and_then(Value::as_bool) == Some(true);
            let session_id = capture.get("sessionId").cloned();
            let target_id = capture.get("targetId").cloned();
            let mut seen: Vec<u64> = Vec::new();
            let mut matches: Vec<Value> = Vec::new();
            'frames_loop: for nodes_value in &frames {
                let Some(nodes) = nodes_value.as_array() else {
                    continue;
                };
                for node_value in nodes {
                    let Some(node) = node_value.as_object() else {
                        continue;
                    };
                    if node.get("ignored").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    let backend_id = node
                        .get("backendDOMNodeId")
                        .and_then(Value::as_f64)
                        .filter(|value| value.is_finite())
                        .unwrap_or(0.0);
                    if backend_id == 0.0 || seen.contains(&backend_id.to_bits()) {
                        continue;
                    }
                    seen.push(backend_id.to_bits());
                    let role = ax_text(node.get("role")).to_lowercase();
                    let name = slice500(&ax_text(node.get("name")));
                    let description = slice500(&ax_text(node.get("description")));
                    let matched = if target_kind == "role" {
                        let target_role = field_str(&target, "role").unwrap_or("").to_lowercase();
                        let target_name = target.get("name").and_then(Value::as_str).unwrap_or("");
                        (allow_non_actionable || actionable_roles.contains(&role))
                            && role == target_role
                            && (target_name.is_empty() || text_matches(&name, target_name, target_exact))
                    } else {
                        let target_text = field_str(&target, "text").unwrap_or("");
                        actionable_roles.contains(&role)
                            && [name.as_str(), description.as_str()]
                                .iter()
                                .any(|value| text_matches(value, target_text, target_exact))
                    };
                    if !matched {
                        continue;
                    }
                    let mut entry = serde_json::json!({
                        "backendNodeId": backend_id,
                        "role": role,
                        "name": name,
                    });
                    if let (Some(session), Some(record)) = (&session_id, entry.as_object_mut()) {
                        record.insert("sessionId".to_string(), session.clone());
                    }
                    if let (Some(target_value), Some(record)) = (&target_id, entry.as_object_mut()) {
                        record.insert("targetId".to_string(), target_value.clone());
                    }
                    matches.push(entry);
                    if matches.len() >= limit {
                        break 'frames_loop;
                    }
                }
            }
            string_result(&Value::Array(matches).to_string())
        }
        "actionableNodes" => {
            let roles_value = request.get("roles").cloned().unwrap_or(Value::Array(Vec::new()));
            let limit_number = request.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
            let limit_text = if limit_number <= 0.0 {
                "0".to_string()
            } else if limit_number.fract() == 0.0 && limit_number <= 9_007_199_254_740_992.0 {
                (limit_number as i64).to_string()
            } else {
                limit_number.to_string()
            };
            let max_scanned = request.get("maxScannedNodes").and_then(Value::as_i64).unwrap_or(0);
            let skip_hidden = field_str(&request, "skipHidden").unwrap_or("").to_string();
            let mut result = String::new();
    result.push_str("(() => {\n    const roles = new Set(");
    result.push_str(&serde_json::to_string(&roles_value).unwrap_or_default());
    result.push_str(");\n    const roots = [document];\n    const seenRoots = new Set();\n    const inView = [];\n    const outside = [];\n    let scanned = 0;\n    const isInView = node => {\n      const view = node.ownerDocument.defaultView;\n      const width = view?.innerWidth ?? 0;\n      const height = view?.innerHeight ?? 0;\n      return [...node.getClientRects()].some(rect => rect.bottom > 0 && rect.right > 0 && rect.top < height && rect.left < width);\n    };\n    const isCandidate = node => {\n      if (node.nodeType !== 1) return false;\n      const explicitRole = (node.getAttribute('role') || '').trim().split(/\\\\s+/)[0].toLowerCase();\n      const tag = node.localName;\n      const semantic = tag === 'button' || tag === 'summary' || (tag === 'a' && node.hasAttribute('href')) ||\n        tag === 'select' || tag === 'textarea' || (tag === 'input' && node.type !== 'hidden') || node.isContentEditable;\n      if (!semantic && !roles.has(explicitRole)) return false;\n      return node.getClientRects().length > 0;\n    };\n    const limit = ");
    result.push_str(&limit_text);
    result.push_str(";\n    while (roots.length && scanned < ");
    result.push_str(&max_scanned.to_string());
    result.push_str(" && inView.length < limit) {\n      const root = roots.shift();\n      if (!root || seenRoots.has(root)) continue;\n      seenRoots.add(root);\n      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT, ");
    result.push_str(&skip_hidden);
    result.push_str(");\n      let node;\n      while ((node = walker.nextNode()) && scanned < ");
    result.push_str(&max_scanned.to_string());
    result.push_str(" && inView.length < limit) {\n        scanned++;\n        if (node.shadowRoot) roots.push(node.shadowRoot);\n        if (node.localName === 'iframe' || node.localName === 'frame') {\n          try { if (node.contentDocument) roots.push(node.contentDocument); } catch {}\n        }\n        if (!isCandidate(node)) continue;\n        if (isInView(node)) inView.push(node);\n        else if (outside.length < limit) outside.push(node);\n      }\n    }\n    return [...inView, ...outside].slice(0, limit);\n  })()");
            string_result(&result)
        }
        "skipHiddenSubtrees" => {
            let rule = field_str(&request, "rule").unwrap_or("");
            let strict = rule == "strict";
            let drawn_check = if rule != "drawn" { "true" } else { "false" };
            let max_nodes = request
                .get("maxScannedNodes")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            let svg_tags_json = field_str(&request, "svgTagsJson").ok_or_else(invalid)?;
            let script = format!(
                "{{ acceptNode: node => {{\n  if (node.nodeType !== 1) return NodeFilter.FILTER_ACCEPT;\n  if (scanned >= {max_nodes}) return NodeFilter.FILTER_ACCEPT;\n  let hidden = node.namespaceURI === 'http://www.w3.org/2000/svg' && {svg_tags_json}.includes(node.localName);\n  hidden ||= Element.prototype.hasAttribute.call(node, 'hidden') || ({drawn_check} && Element.prototype.hasAttribute.call(node, 'inert')) || ({strict} && String(node.getAttribute('aria-hidden')).toLowerCase() === 'true');\n  if (!hidden) {{\n    const style = node.ownerDocument.defaultView?.getComputedStyle(node);\n    hidden = !style || style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse' || style.contentVisibility === 'hidden' || ({strict} && style.opacity === '0');\n  }}\n  if (hidden) {{\n    scanned++;\n    return NodeFilter.FILTER_REJECT;\n  }}\n  return NodeFilter.FILTER_ACCEPT;\n}} }}"
            );
            string_result(&script)
        }
        "fallbackRoleKind" => {
            let tag = field_str(&request, "tag").unwrap_or("");
            let role = field_str(&request, "roleToken").unwrap_or("");
            let type_attr = field_str(&request, "typeAttr");
            let value = if !role.is_empty() && role != "none" && role != "presentation" {
                role.to_string()
            } else if tag == "button" || tag == "summary" {
                "button".to_string()
            } else if tag == "a" {
                "link".to_string()
            } else if tag == "select" {
                if field_bool(&request, "hasMultiple") {
                    "listbox".to_string()
                } else {
                    "combobox".to_string()
                }
            } else if tag == "textarea" || field_bool(&request, "contenteditablePresent") {
                "textbox".to_string()
            } else if tag != "input" {
                String::new()
            } else {
                match type_attr {
                    Some("checkbox") => "checkbox".to_string(),
                    Some("radio") => "radio".to_string(),
                    Some("range") => "slider".to_string(),
                    Some("number") => "spinbutton".to_string(),
                    Some("button") | Some("submit") | Some("reset") | Some("image") => "button".to_string(),
                    _ => "textbox".to_string(),
                }
            };
            string_result(&value)
        }
        "nodeAttributePairs" => {
            let raw = request.get("raw").and_then(Value::as_array).ok_or_else(invalid)?;
            let strings: Vec<&str> = raw.iter().filter_map(Value::as_str).collect();
            let mut pairs: Vec<Value> = Vec::new();
            let mut index = 0usize;
            while index + 1 < strings.len() {
                let name = strings[index].to_lowercase();
                let attribute = strings[index + 1];
                let mut pair = Map::new();
                pair.insert("name".to_string(), Value::String(name));
                pair.insert("value".to_string(), Value::String(attribute.to_string()));
                pairs.push(Value::Object(pair));
                index += 2;
            }
            let mut result = Map::new();
            result.insert("pairs".to_string(), Value::Array(pairs));
            Ok(Value::Object(result))
        }
        "boundSerialized" => bound_serialized(&request),
        "boundStepKind" => {
            let over = field_bool(&request, "bytesOver");
            let kind = if !over {
                "done"
            } else if field_bool(&request, "hasText") {
                "text"
            } else if field_bool(&request, "hasElements") {
                "elements"
            } else if field_bool(&request, "hasDiagnostics") {
                "diagnostics"
            } else if field_bool(&request, "hasActions") {
                "actions"
            } else {
                "throw"
            };
            string_result(kind)
        }
        "redactedSlice" => {
            let cleaned = field_str(&request, "cleaned");
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let value = match cleaned {
                None => String::new(),
                Some(text) => {
                    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
                    let decoded: Result<String, _> =
                        std::char::decode_utf16(units.iter().copied()).collect();
                    decoded.map_err(|_| invalid())?
                }
            };
            string_result(&value)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_cdp_snapshot_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_cdp_snapshot_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
