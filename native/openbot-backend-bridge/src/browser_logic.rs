use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn arg_str<'a>(input: &'a Map<String, Value>, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

fn arg_bool(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn number_of(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|candidate| candidate.is_finite())
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

fn arg_f64(input: &Map<String, Value>, key: &str) -> f64 {
    number_of(input.get(key))
}

fn record_of(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn js_number_text(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    serde_json::Number::from_f64(value)
        .map(|number| number.to_string())
        .unwrap_or_else(|| "0".to_string())
}

fn json_number(value: f64) -> Value {
    if !value.is_finite() {
        return Value::Null;
    }
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        return Value::from(value as i64);
    }
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn stringify(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

fn slice_utf16(text: &str, limit: usize) -> String {
    let mut units = 0usize;
    let mut output = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > limit {
            break;
        }
        units += width;
        output.push(character);
    }
    output
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'
            | '\u{000a}'
            | '\u{000b}'
            | '\u{000c}'
            | '\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn collapse_js_whitespace(text: &str) -> String {
    let mut output = String::new();
    let mut pending_space = false;
    for character in text.chars() {
        if is_js_space(character) {
            if !output.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            output.push(' ');
            pending_space = false;
        }
        output.push(character);
    }
    output
}

fn string_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

fn ax_value_text(value: Option<&Value>) -> String {
    let inner = value
        .and_then(Value::as_object)
        .and_then(|record| record.get("value"));
    match inner {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn node_attributes(node: &Map<String, Value>) -> HashMap<String, String> {
    let mut attributes: HashMap<String, String> = HashMap::new();
    if let Some(Value::Array(raw)) = node.get("attributes") {
        let strings: Vec<&str> = raw.iter().filter_map(Value::as_str).collect();
        let mut index = 0usize;
        while index + 1 < strings.len() {
            attributes.insert(
                strings[index].to_lowercase(),
                strings[index + 1].to_string(),
            );
            index += 2;
        }
    }
    attributes
}

fn node_tag(node: &Map<String, Value>) -> String {
    let local = node.get("localName").and_then(Value::as_str).unwrap_or("");
    let chosen = if !local.is_empty() {
        local
    } else {
        node.get("nodeName").and_then(Value::as_str).unwrap_or("")
    };
    chosen.to_lowercase()
}

fn fallback_role_node(node: &Map<String, Value>) -> String {
    let tag = node_tag(node);
    let attributes = node_attributes(node);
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
    if !role_token.is_empty() && role_token != "none" && role_token != "presentation" {
        return role_token;
    }
    if tag == "button" || tag == "summary" {
        return "button".to_string();
    }
    if tag == "a" {
        return "link".to_string();
    }
    if tag == "select" {
        return if attributes.contains_key("multiple") {
            "listbox".to_string()
        } else {
            "combobox".to_string()
        };
    }
    if tag == "textarea" || attributes.contains_key("contenteditable") {
        return "textbox".to_string();
    }
    if tag != "input" {
        return String::new();
    }
    match attributes.get("type").map(|text| text.as_str()) {
        Some("checkbox") => "checkbox".to_string(),
        Some("radio") => "radio".to_string(),
        Some("range") => "slider".to_string(),
        Some("number") => "spinbutton".to_string(),
        Some("button" | "submit" | "reset" | "image") => "button".to_string(),
        _ => "textbox".to_string(),
    }
}

fn control_identity_fallback(
    node: &Map<String, Value>,
    ax: Option<&Map<String, Value>>,
    visible_text: &str,
) -> (String, String) {
    let attributes = node_attributes(node);
    let fallback = fallback_role_node(node);
    let ax_usable = ax.is_some_and(|entry| entry.get("ignored") != Some(&Value::Bool(true)));
    if ax_usable {
        let ax = ax.unwrap();
        let ax_role = ax_value_text(ax.get("role")).to_lowercase();
        let role = if ax_role.is_empty() {
            fallback
        } else {
            ax_role
        };
        let name = slice_utf16(&ax_value_text(ax.get("name")), 500);
        return (role, name);
    }
    let local_is_input = node.get("localName").and_then(Value::as_str) == Some("input");
    let value = if local_is_input && fallback == "button" {
        let primary = attributes.get("value").cloned().unwrap_or_default();
        if !primary.is_empty() {
            primary
        } else {
            attributes.get("alt").cloned().unwrap_or_default()
        }
    } else {
        String::new()
    };
    let mut chosen = String::new();
    for candidate in [
        attributes.get("aria-label").cloned().unwrap_or_default(),
        visible_text.to_string(),
        value,
        attributes.get("placeholder").cloned().unwrap_or_default(),
        attributes.get("title").cloned().unwrap_or_default(),
    ] {
        if !candidate.is_empty() {
            chosen = candidate;
            break;
        }
    }
    (fallback, slice_utf16(&chosen, 500))
}

fn decode_pointer_point_js(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    if !matches!(record.get("x"), Some(Value::Number(_)))
        || !matches!(record.get("y"), Some(Value::Number(_)))
    {
        return None;
    }
    Some(json!({
        "x": record.get("x").cloned().unwrap_or(Value::Null),
        "y": record.get("y").cloned().unwrap_or(Value::Null),
    }))
}

fn described_match_op(input: &Map<String, Value>) -> Value {
    let description = input.get("r").unwrap_or(&Value::Null);
    let node = record_of(description.get("node"));
    let backend_node_id = number_of(node.and_then(|record| record.get("backendNodeId")));
    if backend_node_id == 0.0 {
        return Value::Null;
    }
    let node_record = node.cloned().unwrap_or_default();
    let role = fallback_role_node(&node_record);
    let name = arg_str(input, "n").to_string();
    let location = record_of(input.get("l"));
    let mut out = Map::new();
    out.insert("backendNodeId".to_string(), json_number(backend_node_id));
    if let Some(session_id) = location
        .and_then(|record| record.get("sessionId"))
        .and_then(Value::as_str)
    {
        out.insert(
            "sessionId".to_string(),
            Value::String(session_id.to_string()),
        );
    }
    if let Some(target_id) = location
        .and_then(|record| record.get("targetId"))
        .and_then(Value::as_str)
    {
        out.insert("targetId".to_string(), Value::String(target_id.to_string()));
    }
    out.insert("role".to_string(), Value::String(role));
    out.insert("name".to_string(), Value::String(name));
    Value::Object(out)
}

fn snapshot_frame_contexts(tree: &Value, limit: f64) -> Vec<String> {
    let limit = if limit.is_finite() && limit > 0.0 {
        limit
    } else {
        0.0
    };
    let root_origin = tree
        .get("frame")
        .and_then(|frame| frame.get("securityOrigin"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut pending: VecDeque<(Option<&Value>, String)> = VecDeque::new();
    if let Some(children) = tree.get("childFrames").and_then(Value::as_array) {
        for child in children {
            pending.push_back((child.as_object().map(|_| child), root_origin.clone()));
        }
    }
    let mut frames = Vec::new();
    while !pending.is_empty() && (frames.len() as f64) < limit {
        let Some((child, parent_origin)) = pending.pop_front() else {
            break;
        };
        let frame = child
            .and_then(|entry| entry.get("frame"))
            .and_then(Value::as_object);
        let id = frame
            .and_then(|record| record.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let origin = frame
            .and_then(|record| record.get("securityOrigin"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !id.is_empty() && origin != parent_origin {
            frames.push(id);
        }
        if let Some(children) = child
            .and_then(|entry| entry.get("childFrames"))
            .and_then(Value::as_array)
        {
            for next in children {
                pending.push_back((next.as_object().map(|_| next), origin.clone()));
            }
        }
    }
    frames
}

fn snapshot_collection_ids(result: &Value, limit: f64) -> Vec<String> {
    let Some(entries) = result.as_array() else {
        return Vec::new();
    };
    let limit = if limit.is_finite() && limit > 0.0 {
        limit.floor() as usize
    } else {
        0
    };
    let mut rows: Vec<(f64, usize, String)> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let name = record.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let value = record
            .get("value")
            .and_then(Value::as_object)
            .and_then(|value| value.get("objectId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if value.is_empty() {
            continue;
        }
        let position = name.parse::<f64>().unwrap_or(f64::INFINITY);
        rows.push((position, index, value.to_string()));
    }
    rows.sort_by(|left, right| {
        left.0
            .total_cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    rows.into_iter()
        .take(limit)
        .map(|(_, _, value)| value)
        .collect()
}

fn snapshot_page_summary_result(input: &Map<String, Value>) -> Value {
    let result = input.get("r").unwrap_or(&Value::Null);
    let value = result
        .get("result")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("value"))
        .and_then(Value::as_object);
    json!({
        "t": value.and_then(|entry| entry.get("text")).map(|entry| string_value(Some(entry))).unwrap_or_default(),
        "d": value.and_then(|entry| entry.get("truncated")) == Some(&Value::Bool(true)),
        "v": value.and_then(|entry| entry.get("hasVisualSurface")) == Some(&Value::Bool(true)),
        "f": value.and_then(|entry| entry.get("hasFrame")) == Some(&Value::Bool(true)),
        "r": value.and_then(|entry| entry.get("hasRoot")) != Some(&Value::Bool(false)),
    })
}

fn snapshot_focus_result(input: &Map<String, Value>) -> Value {
    let result = input.get("r").unwrap_or(&Value::Null);
    let Some(value) = result
        .get("result")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("value"))
        .and_then(Value::as_object)
    else {
        return Value::Null;
    };
    let role = string_value(value.get("role"));
    json!({
        "tag": string_value(value.get("tag")),
        "role": if role.is_empty() { Value::Null } else { Value::String(role) },
        "name": string_value(value.get("name")),
        "editable": value.get("editable") == Some(&Value::Bool(true)),
        "inFrame": value.get("inFrame") == Some(&Value::Bool(true)),
    })
}

fn snapshot_candidate_texts(input: &Map<String, Value>) -> Value {
    let result = input.get("r").unwrap_or(&Value::Null);
    let values = result
        .get("result")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("value"))
        .and_then(Value::as_array);
    let mut out = Vec::new();
    if let Some(values) = values {
        for value in values {
            let Some(record) = value.as_object() else {
                continue;
            };
            out.push(json!({
                "tag": string_value(record.get("tag")),
                "text": string_value(record.get("text")),
                "item": string_value(record.get("item")),
            }));
        }
    }
    Value::Array(out)
}

fn snapshot_candidates(input: &Map<String, Value>) -> Value {
    let revision = arg_f64(input, "r");
    let capture = record_of(input.get("c"));
    let target_id = capture
        .and_then(|record| record.get("targetId"))
        .and_then(Value::as_str);
    let frame_url = arg_str(input, "f").to_string();
    let drawn_only = arg_bool(input, "d");
    let own_frame = arg_bool(input, "o");
    let max_element_value = arg_f64(input, "m");
    let remaining = arg_f64(input, "n");
    let remaining = if remaining.is_finite() && remaining > 0.0 {
        remaining.floor() as usize
    } else {
        0
    };
    let states: Vec<String> = input
        .get("s")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let candidates = input
        .get("l")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut elements: Vec<Value> = Vec::new();
    let mut targets: Vec<Value> = Vec::new();
    for candidate in candidates.into_iter().take(remaining) {
        let Some(candidate_record) = candidate.as_object() else {
            continue;
        };
        let ax = candidate_record
            .get("ax")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let properties: Vec<&Map<String, Value>> = ax
            .get("properties")
            .and_then(Value::as_array)
            .map(|entries| entries.iter().filter_map(Value::as_object).collect())
            .unwrap_or_default();
        let mut element_states: Vec<Value> = Vec::new();
        for property in properties {
            let name = string_value(property.get("name"));
            if !states.iter().any(|state| state == &name) {
                continue;
            }
            element_states.push(Value::String(format!(
                "{name}:{}",
                ax_value_text(property.get("value"))
            )));
        }
        let node = candidate_record
            .get("node")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let frame_id = {
            let from_node = string_value(node.get("frameId"));
            if !from_node.is_empty() {
                from_node
            } else {
                target_id.unwrap_or("").to_string()
            }
        };
        let ref_text = format!(
            "{}:{}:{}",
            js_number_text(revision),
            target_id.unwrap_or("main"),
            js_number_text(number_of(candidate_record.get("backendNodeId")))
        );
        let tag = {
            let local = string_value(node.get("localName"));
            if !local.is_empty() {
                local
            } else {
                string_value(node.get("nodeName"))
            }
        }
        .to_lowercase();
        let description = slice_utf16(&ax_value_text(ax.get("description")), 500);
        let value_text = slice_utf16(
            &ax_value_text(ax.get("value")),
            if max_element_value.is_finite() && max_element_value >= 0.0 {
                max_element_value.floor() as usize
            } else {
                2000
            },
        );
        let disabled = element_states
            .iter()
            .any(|state| state.as_str() == Some("disabled:true"));
        let frame = if frame_id.is_empty() {
            Value::Null
        } else {
            json!({ "id": frame_id, "url": frame_url.clone() })
        };
        let element = json!({
            "ref": ref_text.clone(),
            "role": string_value(candidate_record.get("role")),
            "name": string_value(candidate_record.get("name")),
            "description": description,
            "tag": tag,
            "value": if value_text.is_empty() { Value::Null } else { Value::String(value_text) },
            "states": element_states,
            "disabled": disabled,
            "bounds": Value::Null,
            "frame": frame,
        });
        elements.push(element.clone());
        let mut target = Map::new();
        target.insert(
            "backendNodeId".to_string(),
            candidate_record
                .get("backendNodeId")
                .cloned()
                .unwrap_or(Value::Null),
        );
        if let Some(target_id) = target_id {
            target.insert("targetId".to_string(), Value::String(target_id.to_string()));
        }
        target.insert("element".to_string(), element);
        target.insert(
            "visibleText".to_string(),
            Value::String(string_value(candidate_record.get("visibleText"))),
        );
        if drawn_only {
            target.insert("drawnOnly".to_string(), Value::Bool(true));
        }
        if own_frame {
            target.insert("ownFrame".to_string(), Value::Bool(true));
        }
        targets.push(Value::Array(vec![
            Value::String(ref_text),
            Value::Object(target),
        ]));
    }
    json!({ "e": elements, "t": targets })
}

fn snapshot_actionable_candidate(input: &Map<String, Value>) -> Value {
    let description = input.get("d").unwrap_or(&Value::Null);
    let Some(node) = description.get("node").and_then(Value::as_object) else {
        return Value::Null;
    };
    let backend_node_id = number_of(node.get("backendNodeId"));
    if backend_node_id == 0.0 {
        return Value::Null;
    }
    let partial = input.get("p").unwrap_or(&Value::Null);
    let ax_nodes: Vec<&Map<String, Value>> = partial
        .get("nodes")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    let ax = ax_nodes
        .iter()
        .find(|candidate| number_of(candidate.get("backendDOMNodeId")) == backend_node_id)
        .or_else(|| ax_nodes.first())
        .copied();
    if !arg_bool(input, "w")
        && ax.is_none_or(|entry| entry.get("ignored") == Some(&Value::Bool(true)))
    {
        return Value::Null;
    }
    let visible_text_result = input.get("v").unwrap_or(&Value::Null);
    let visible_text = visible_text_result
        .get("result")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("value"))
        .map(|entry| string_value(Some(entry)))
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("backendNodeId".to_string(), json_number(backend_node_id));
    out.insert("node".to_string(), Value::Object(node.clone()));
    if let Some(record) = ax {
        out.insert("ax".to_string(), Value::Object(record.clone()));
    }
    out.insert("visibleText".to_string(), Value::String(visible_text));
    Value::Object(out)
}

fn snapshot_actionable_filter(input: &Map<String, Value>) -> Value {
    let pending = input
        .get("p")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let identities = input
        .get("i")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let roles: Vec<String> = input
        .get("r")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let remaining = arg_f64(input, "n");
    let remaining = if remaining.is_finite() && remaining > 0.0 {
        remaining.floor() as usize
    } else {
        0
    };
    let mut out: Vec<Value> = Vec::new();
    for (index, candidate) in pending.iter().enumerate() {
        if out.len() >= remaining {
            break;
        }
        let Some(identity) = identities.get(index).and_then(Value::as_object) else {
            continue;
        };
        let role = string_value(identity.get("role"));
        if !roles.iter().any(|entry| entry == &role) {
            continue;
        }
        let Some(candidate_record) = candidate.as_object() else {
            continue;
        };
        let mut identified = candidate_record.clone();
        let ax = candidate_record
            .get("ax")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| json!({}));
        identified.insert("ax".to_string(), ax);
        identified.insert("role".to_string(), Value::String(role));
        identified.insert(
            "name".to_string(),
            Value::String(string_value(identity.get("name"))),
        );
        out.push(Value::Object(identified));
    }
    Value::Array(out)
}

fn snapshot_text_result(input: &Map<String, Value>) -> Value {
    let parts: Vec<String> = input
        .get("p")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let joined = parts.join(" ");
    let collapsed = collapse_js_whitespace(&joined);
    let max_text = arg_f64(input, "x");
    let max_elements = arg_f64(input, "y");
    let elements_length = arg_f64(input, "l");
    let too_long = (collapsed.encode_utf16().count() as f64) > max_text;
    let too_many = elements_length >= max_elements;
    json!({
        "t": collapsed,
        "d": arg_bool(input, "d") || too_long || too_many,
    })
}

fn js_number_digits(character: char) -> bool {
    character.is_ascii_digit()
}

fn scrub_text_once(text: &str, numbers: &[String], document_values: &[(String, String)]) -> String {
    let mut current: Vec<char> = text.chars().collect();
    for digits in numbers {
        let pattern: Vec<char> = digits.chars().collect();
        if pattern.is_empty() {
            continue;
        }
        let mut output = String::new();
        let mut index = 0usize;
        while index < current.len() {
            let mut matched_end = None;
            if current[index] == pattern[0] && (index == 0 || !js_number_digits(current[index - 1]))
            {
                let mut cursor = index + 1;
                let mut matched = true;
                for needed in pattern.iter().skip(1) {
                    while cursor < current.len()
                        && (is_js_space(current[cursor])
                            || current[cursor] == '.'
                            || current[cursor] == '-')
                    {
                        cursor += 1;
                    }
                    if cursor >= current.len() || current[cursor] != *needed {
                        matched = false;
                        break;
                    }
                    cursor += 1;
                }
                if matched && (cursor >= current.len() || !js_number_digits(current[cursor])) {
                    matched_end = Some(cursor);
                }
            }
            if let Some(end) = matched_end {
                let tail: String = digits
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<Vec<char>>()
                    .into_iter()
                    .rev()
                    .collect();
                output.push_str("•••• ");
                output.push_str(&tail);
                index = end;
            } else {
                output.push(current[index]);
                index += 1;
            }
        }
        current = output.chars().collect();
    }
    for (kind, value) in document_values {
        let pattern: Vec<char> = value.chars().collect();
        if pattern.is_empty() {
            continue;
        }
        let mut output = String::new();
        let mut index = 0usize;
        while index < current.len() {
            let mut matched = index + pattern.len() <= current.len();
            if matched {
                for (offset, needed) in pattern.iter().enumerate() {
                    if current[index + offset] != *needed {
                        matched = false;
                        break;
                    }
                }
            }
            if matched {
                let before = if index == 0 {
                    None
                } else {
                    Some(current[index - 1])
                };
                let after = current.get(index + pattern.len()).copied();
                let allowed = match kind.as_str() {
                    "digits" => {
                        !before.is_some_and(js_number_digits)
                            && !after.is_some_and(js_number_digits)
                    }
                    "word" => {
                        let is_word =
                            |character: char| character.is_alphabetic() || character.is_numeric();
                        !before.is_some_and(is_word) && !after.is_some_and(is_word)
                    }
                    _ => true,
                };
                if allowed {
                    output.push_str("•••");
                    index += pattern.len();
                    continue;
                }
            }
            output.push(current[index]);
            index += 1;
        }
        current = output.chars().collect();
    }
    current.into_iter().collect()
}

fn parse_scrub_spec(
    input: &Map<String, Value>,
) -> Result<(Vec<String>, Vec<(String, String)>), String> {
    let numbers: Vec<String> = input
        .get("n")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let document_values: Vec<(String, String)> = input
        .get("d")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(|entry| {
            let record = entry.as_object()?;
            let value = record.get("value").and_then(Value::as_str)?.to_string();
            let kind = record
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("plain")
                .to_string();
            Some((kind, value))
        })
        .collect();
    Ok((numbers, document_values))
}

fn scrub_json_value(
    value: &Value,
    numbers: &[String],
    document_values: &[(String, String)],
) -> Value {
    match value {
        Value::String(text) => Value::String(scrub_text_once(text, numbers, document_values)),
        Value::Array(entries) => Value::Array(
            entries
                .iter()
                .map(|entry| scrub_json_value(entry, numbers, document_values))
                .collect(),
        ),
        Value::Object(entries) => Value::Object(
            entries
                .iter()
                .map(|(key, entry)| {
                    (
                        key.clone(),
                        scrub_json_value(entry, numbers, document_values),
                    )
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn js_template_value(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => stringify(other),
    }
}

fn dialog_tab_result(input: &Map<String, Value>) -> Result<Value, String> {
    let tab_id = text_field(input, "t")?;
    let agent = arg_bool(input, "a");
    let id = input.get("i").and_then(Value::as_str);
    let dialog_type = text_field(input, "y")?;
    let message = text_field(input, "m")?;
    if dialog_type != "alert" && dialog_type != "confirm" {
        return Ok(Value::Null);
    }
    let mut dialog = Map::new();
    if agent {
        dialog.insert(
            "id".to_string(),
            Value::String(id.unwrap_or("").to_string()),
        );
    }
    dialog.insert("type".to_string(), Value::String(dialog_type.to_string()));
    dialog.insert("message".to_string(), Value::String(message.to_string()));
    let mut out = Map::new();
    out.insert("tabId".to_string(), Value::String(tab_id.to_string()));
    out.insert("dialog".to_string(), Value::Object(dialog));
    out.insert(
        "note".to_string(),
        Value::String(
            if agent {
                "The page opened a dialog. Answer it with handle_dialog. Do not repeat the action: its input reached the page."
            } else {
                "The page opened a dialog that only a person can answer. Ask the user to answer it, then read the tab again."
            }
            .to_string(),
        ),
    );
    Ok(Value::Object(out))
}

fn snapshot_body(input: &Map<String, Value>) -> Value {
    let parsed = record_of(input.get("p"));
    let elements = parsed
        .and_then(|record| record.get("elements"))
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let text = parsed
        .and_then(|record| record.get("text"))
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    let truncated = parsed
        .and_then(|record| record.get("truncated"))
        .cloned()
        .unwrap_or(Value::Bool(false));
    let mut out = Map::new();
    out.insert(
        "tabId".to_string(),
        input.get("i").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "revision".to_string(),
        input.get("r").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "title".to_string(),
        input.get("l").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "url".to_string(),
        input.get("u").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "loading".to_string(),
        input.get("o").cloned().unwrap_or(Value::Bool(false)),
    );
    out.insert(
        "viewport".to_string(),
        input.get("v").cloned().unwrap_or(Value::Null),
    );
    out.insert("text".to_string(), text);
    out.insert("elements".to_string(), elements);
    out.insert("truncated".to_string(), truncated);
    out.insert(
        "focus".to_string(),
        input.get("f").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "diagnostics".to_string(),
        input
            .get("d")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    out.insert(
        "actions".to_string(),
        input
            .get("a")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    Value::Object(out)
}

fn snapshot_retained_targets(input: &Map<String, Value>) -> Value {
    let targets = input
        .get("t")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut retained: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(elements) = input.get("e").and_then(Value::as_array) {
        for element in elements {
            if let Some(reference) = element.get("ref").and_then(Value::as_str) {
                retained.insert(reference.to_string());
            }
        }
    }
    Value::Array(
        targets
            .into_iter()
            .filter(|pair| {
                pair.as_array()
                    .and_then(|entries| entries.first())
                    .and_then(Value::as_str)
                    .is_some_and(|reference| retained.contains(reference))
            })
            .collect(),
    )
}

fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0f));
        }
    }
    out
}

fn encode_form_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'*' | b'-' | b'.' | b'_');
        if keep {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0f));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    HEX[(nibble & 0x0f) as usize] as char
}

fn document_secret_forms(input: &Map<String, Value>) -> Result<Value, String> {
    let secret = text_field(input, "s")?;
    Ok(json!([
        secret,
        encode_component(secret),
        encode_form_component(secret),
    ]))
}

fn url_origin_text(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let colon = trimmed.find(':')?;
    let scheme = trimmed[..colon].to_ascii_lowercase();
    if scheme.is_empty()
        || !scheme
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    {
        return None;
    }
    if scheme == "blob" {
        let inner = &trimmed[colon + 1..];
        return Some(url_origin_text(inner).unwrap_or_else(|| "null".to_string()));
    }
    let special = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp");
    if !special {
        return Some("null".to_string());
    }
    let after = &trimmed[colon + 1..];
    let slash = after.len() - after.trim_start_matches('/').len();
    let tail = &after[slash..];
    let end = tail
        .find(|ch| matches!(ch, '/' | '?' | '#'))
        .unwrap_or(tail.len());
    let authority = &tail[..end];
    if authority.is_empty() {
        return None;
    }
    let host_port = match authority.rfind('@') {
        Some(index) => &authority[index + 1..],
        None => authority,
    };
    if host_port.is_empty() {
        return None;
    }
    let (host, port_text) = if host_port.starts_with('[') {
        let close = host_port.find(']')?;
        let host = host_port[..=close].to_ascii_lowercase();
        let rest = &host_port[close + 1..];
        let port = if let Some(value) = rest.strip_prefix(':') {
            Some(value)
        } else if rest.is_empty() {
            None
        } else {
            return None;
        };
        (host, port)
    } else if let Some(index) = host_port.rfind(':') {
        (
            host_port[..index].to_ascii_lowercase(),
            Some(&host_port[index + 1..]),
        )
    } else {
        (host_port.to_ascii_lowercase(), None)
    };
    if host.is_empty() {
        return None;
    }
    let default_port = match scheme.as_str() {
        "http" | "ws" => Some(80u32),
        "https" | "wss" => Some(443u32),
        "ftp" => Some(21u32),
        _ => None,
    };
    let mut port_suffix = String::new();
    if let Some(port_text) = port_text
        && !port_text.is_empty()
    {
        let parsed: u32 = port_text.parse().ok()?;
        if Some(parsed) != default_port {
            port_suffix = format!(":{parsed}");
        }
    }
    Some(format!("{scheme}://{host}{port_suffix}"))
}

fn challenge_plan(input: &Map<String, Value>) -> Value {
    let secret = arg_bool(input, "s");
    let url = arg_str(input, "u");
    let challenge = input.get("c").cloned().unwrap_or(Value::Null);
    let cleared_vendor = input.get("v").and_then(Value::as_str);
    let elapsed = arg_f64(input, "e");
    let documents_same = arg_bool(input, "d");
    let prior_wait = arg_f64(input, "p");
    let wait_document_matches = arg_bool(input, "w");
    let wait_waited_ms = arg_f64(input, "x");
    let check_after_takeover = input.get("t").and_then(Value::as_str);
    let click_document_matches = arg_bool(input, "m");
    let wait_ms = arg_f64(input, "W");
    let poll_ms = arg_f64(input, "P");
    let http_sign_in = arg_bool(input, "h");
    let challenge_kind = challenge.get("kind").and_then(Value::as_str);
    let update_wait = cleared_vendor.is_some() && challenge_kind == Some("non-interactive");
    let waited_ms = elapsed + if documents_same { prior_wait } else { 0.0 };
    let has_challenge = js_truthy(Some(&challenge));
    let waited_for_check = if wait_document_matches {
        wait_waited_ms
    } else if documents_same {
        prior_wait
    } else {
        0.0
    };
    let checking = wait_ms - waited_for_check > poll_ms;
    let origin = url_origin_text(url).unwrap_or_default();
    let after_takeover_present = check_after_takeover.is_some();
    let delete_after_takeover = !has_challenge || check_after_takeover != Some(origin.as_str());
    let checkbox = challenge.get("checkbox").cloned().unwrap_or(Value::Null);
    let checkbox_truthy = js_truthy(Some(&checkbox));
    let click_eligible = has_challenge
        && checkbox_truthy
        && !after_takeover_present
        && challenge_kind != Some("block")
        && !(challenge_kind == Some("non-interactive") && checking)
        && !click_document_matches;
    let click_once = if click_eligible {
        checkbox
    } else {
        Value::Null
    };
    let describe_waited = if cleared_vendor.is_none() {
        0.0
    } else {
        elapsed
    };
    json!({
        "u": update_wait,
        "w": json_number(waited_ms),
        "c": !secret,
        "s": has_challenge,
        "o": origin,
        "d": delete_after_takeover,
        "n": click_eligible,
        "h": http_sign_in,
        "q": {
            "d": challenge,
            "v": cleared_vendor,
            "w": json_number(describe_waited),
            "c": checking,
            "k": click_once,
            "a": after_takeover_present,
        },
    })
}

fn css_nth_plan(input: &Map<String, Value>) -> Value {
    let matches = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let nth = arg_f64(input, "n");
    let index = if nth.is_finite() && nth >= 0.0 && nth.fract() == 0.0 {
        Some(nth as usize)
    } else {
        None
    };
    let chosen = index.and_then(|position| matches.get(position).cloned());
    let mut release = Vec::new();
    let mut kept = Vec::new();
    for (position, entry) in matches.iter().enumerate() {
        if Some(position) == index && chosen.is_some() {
            kept.push(entry.clone());
        } else {
            release.push(entry.clone());
        }
    }
    let missing = if chosen.is_none() && !release.is_empty() {
        json_number(release.len() as f64)
    } else {
        Value::Null
    };
    json!({ "r": release, "k": kept, "s": missing })
}

fn secret_enter_plan(input: &Map<String, Value>) -> Value {
    let nodes = record_of(input.get("n"));
    let inputs = nodes
        .and_then(|record| record.get("inputs"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let fingerprints = nodes
        .and_then(|record| record.get("fingerprints"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kinds = nodes
        .and_then(|record| record.get("kinds"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let hidden_passwords = nodes
        .and_then(|record| record.get("hiddenPasswords"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let values = input
        .get("v")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let vault = arg_bool(input, "u");
    let submission = arg_str(input, "m");
    let has_button = nodes
        .and_then(|record| record.get("button"))
        .is_some_and(Value::is_object);
    let has_companion = nodes
        .and_then(|record| record.get("companion"))
        .is_some_and(Value::is_object);
    let companion_text = if vault && has_companion {
        if values.len() == 1 {
            values
                .first()
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        }
    } else {
        Value::Null
    };
    let mut actions = Vec::new();
    if !(vault && has_companion) {
        for index in 0..inputs.len() {
            let hidden = hidden_passwords
                .get(index)
                .is_some_and(|value| value == &Value::Bool(true));
            let keyed = kinds
                .get(index)
                .and_then(Value::as_object)
                .is_some_and(|kind| {
                    kind.get("password") == Some(&Value::Bool(true))
                        && kind.get("oneTimeCode") != Some(&Value::Bool(true))
                });
            let text = values
                .get(index)
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null);
            let kind = if hidden {
                0
            } else if keyed {
                2
            } else {
                1
            };
            actions.push(json!([index, kind, text]));
        }
    }
    let submit = if submission == "click" && has_button {
        1
    } else if submission == "enter" {
        2
    } else {
        0
    };
    let has_last = !inputs.is_empty();
    let last_fingerprint = if has_last {
        fingerprints
            .get(inputs.len() - 1)
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    json!({
        "c": companion_text,
        "a": actions,
        "s": submit,
        "f": last_fingerprint,
        "h": has_last,
    })
}

fn debugger_message_plan(input: &Map<String, Value>) -> Value {
    let method = arg_str(input, "m");
    let session_id = input.get("s").and_then(Value::as_str);
    let params = record_of(input.get("p"));
    let mut attach = Value::Null;
    if method == "Target.attachedToTarget"
        && let Some(params) = params
    {
        let attached = params
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| session_id.unwrap_or("").to_string());
        let target_info = params.get("targetInfo").and_then(Value::as_object);
        let target_id = target_info
            .and_then(|record| record.get("targetId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let target_type = target_info
            .and_then(|record| record.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if !attached.is_empty() && !target_id.is_empty() && target_type == "iframe" {
            attach = json!({
                "targetId": target_id,
                "sessionId": attached,
                "url": target_info
                    .and_then(|record| record.get("url"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            });
        }
    }
    let no_session = session_id.is_none_or(str::is_empty);
    let dialog_opened = method == "Page.javascriptDialogOpening" && no_session && params.is_some();
    let dialog_closed = method == "Page.javascriptDialogClosed" && no_session;
    let detach = method == "Target.detachedFromTarget" && params.is_some();
    let detach_session = if detach {
        params
            .and_then(|record| record.get("sessionId"))
            .and_then(Value::as_str)
            .unwrap_or("")
    } else {
        ""
    };
    json!({
        "a": attach,
        "o": dialog_opened,
        "c": dialog_closed,
        "d": detach,
        "i": detach_session,
    })
}

fn navigation_event_plan(input: &Map<String, Value>) -> Value {
    let details = record_of(input.get("d"));
    let main = details.and_then(|record| record.get("isMainFrame")) == Some(&Value::Bool(true));
    let same = details.and_then(|record| record.get("isSameDocument")) == Some(&Value::Bool(true));
    let flow = if main {
        Some("clearReferences")
    } else if same {
        None
    } else {
        Some("clearSubframeReferences")
    };
    json!({
        "n": if main { 1 } else { 0 },
        "d": if main && !same { 1 } else { 0 },
        "f": flow,
    })
}

fn secret_kinds(input: &Map<String, Value>) -> Value {
    let raw_kinds = input
        .get("r")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kinds = Vec::new();
    let mut hidden_passwords = Vec::new();
    let mut typed_passwords = Vec::new();
    let mut served_by_worker = false;
    for raw in raw_kinds {
        let kind = raw.as_object();
        kinds.push(json!({
            "password": kind.and_then(|record| record.get("password")) == Some(&Value::Bool(true)),
            "oneTimeCode": kind.and_then(|record| record.get("oneTimeCode")) == Some(&Value::Bool(true)),
        }));
        hidden_passwords.push(Value::Bool(
            kind.and_then(|record| record.get("hiddenPassword")) == Some(&Value::Bool(true)),
        ));
        typed_passwords.push(Value::Bool(
            kind.and_then(|record| record.get("typedPassword")) == Some(&Value::Bool(true)),
        ));
        served_by_worker |=
            kind.and_then(|record| record.get("servedByWorker")) == Some(&Value::Bool(true));
    }
    json!({
        "k": kinds,
        "h": hidden_passwords,
        "t": typed_passwords,
        "w": served_by_worker,
    })
}

fn type_focused_plan(input: &Map<String, Value>) -> Value {
    let text = arg_str(input, "t");
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let characters: Vec<String> = normalized.chars().map(|ch| ch.to_string()).collect();
    let actions: Vec<Value> = characters
        .iter()
        .map(|character| match character.as_str() {
            "\n" => json!({ "k": "enter" }),
            "\t" => json!({ "k": "tab" }),
            _ => json!({ "k": "text", "c": character }),
        })
        .collect();
    json!({ "c": characters, "a": actions })
}

fn diagnostic_object(
    action: &str,
    target: Option<&Value>,
    outcome: &str,
    detail: Option<&str>,
) -> Value {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    if let Some(target) = target.filter(|value| value.is_string()) {
        out.insert("target".to_string(), target.clone());
    }
    out.insert("outcome".to_string(), Value::String(outcome.to_string()));
    if let Some(detail) = detail {
        out.insert("detail".to_string(), Value::String(detail.to_string()));
    }
    Value::Object(out)
}

fn action_success_diagnostic(input: &Map<String, Value>) -> Value {
    let detail = if arg_bool(input, "r") {
        Some("Action completed; the page arrived and still loads after the requested timeout.")
    } else if arg_bool(input, "p") {
        Some("Action completed; page settling exceeded the requested timeout.")
    } else {
        None
    };
    diagnostic_object(arg_str(input, "a"), input.get("t"), "success", detail)
}

fn action_error_diagnostic(input: &Map<String, Value>) -> Value {
    let detail = arg_str(input, "d");
    diagnostic_object(arg_str(input, "a"), input.get("t"), "error", Some(detail))
}

fn action_dialog_diagnostic(input: &Map<String, Value>) -> Value {
    let dialog_type = js_template_value(input.get("y"));
    let detail = format!("The page opened a {dialog_type} dialog.");
    diagnostic_object(
        arg_str(input, "a"),
        input.get("t"),
        "success",
        Some(&detail),
    )
}

fn action_closed_result(input: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    out.insert(
        "tabId".to_string(),
        input.get("i").cloned().unwrap_or(Value::Null),
    );
    out.insert("closed".to_string(), Value::Bool(true));
    if let Some(opener) = input
        .get("o")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        out.insert("openerTabId".to_string(), Value::String(opener.to_string()));
    }
    Value::Object(out)
}

fn stuck_page_message(input: &Map<String, Value>) -> String {
    format!(
        "{} The page does not answer because a script on it keeps running. Reload the tab with navigate direction=reload, which ends the stuck page first, or close the tab.",
        arg_str(input, "t")
    )
}

fn site_recall_mark(input: &Map<String, Value>) -> Value {
    let hostname = arg_str(input, "h");
    if hostname.is_empty() {
        return Value::Null;
    }
    let turn_id = arg_str(input, "t");
    if let Some(recall) = record_of(input.get("s"))
        && recall.get("turnId").and_then(Value::as_str) == Some(turn_id)
        && recall.get("host").and_then(Value::as_str) == Some(hostname)
    {
        return Value::Null;
    }
    json!({ "turnId": turn_id, "host": hostname })
}

fn status_scrub_texts(input: &Map<String, Value>) -> Value {
    let errors = input
        .get("e")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for error in errors {
        let Some(record) = error.as_object() else {
            continue;
        };
        out.push(Value::String(string_value(record.get("message"))));
        if let Some(url) = record.get("url")
            && !url.is_null()
        {
            out.push(url.clone());
        }
    }
    Value::Array(out)
}

fn status_errors(input: &Map<String, Value>) -> Value {
    let errors = input
        .get("e")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let scrubbed = input
        .get("s")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut cursor = 0usize;
    let mut out = Vec::new();
    for error in errors {
        let Some(record) = error.as_object() else {
            continue;
        };
        let original_message = string_value(record.get("message"));
        let message = scrubbed
            .get(cursor)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(original_message);
        cursor += 1;
        let original_url = record.get("url");
        let mut next = record.clone();
        next.insert("message".to_string(), Value::String(message));
        if let Some(url) = original_url
            && !url.is_null()
        {
            let replaced = scrubbed
                .get(cursor)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| string_value(Some(url)));
            cursor += 1;
            next.insert("url".to_string(), Value::String(replaced));
        }
        out.push(Value::Object(next));
    }
    Value::Array(out)
}

fn fill_fields_result(input: &Map<String, Value>) -> Value {
    let tab_id = arg_str(input, "i").to_string();
    let input_completed = arg_bool(input, "c");
    let confirmed = input
        .get("f")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let reason = input
        .get("r")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let uncertain_is_null = input.get("u") == Some(&Value::Null);
    let status = if reason.is_none() {
        "completed"
    } else if input_completed {
        "snapshot_failed"
    } else if !confirmed.is_empty() || !uncertain_is_null {
        "partial"
    } else {
        "refused"
    };
    let mut out = Map::new();
    out.insert("tabId".to_string(), Value::String(tab_id));
    out.insert("status".to_string(), Value::String(status.to_string()));
    out.insert("inputCompleted".to_string(), Value::Bool(input_completed));
    out.insert("confirmed".to_string(), Value::Array(confirmed));
    out.insert(
        "failedIndex".to_string(),
        input.get("x").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "uncertainIndex".to_string(),
        input.get("u").cloned().unwrap_or(Value::Null),
    );
    if let Some(reason) = reason {
        out.insert("reason".to_string(), Value::String(reason.to_string()));
    }
    if let Some(snapshot) = input.get("s").filter(|value| !value.is_null()) {
        out.insert("snapshot".to_string(), snapshot.clone());
    }
    Value::Object(out)
}

fn fill_fields_reason(input: &Map<String, Value>) -> String {
    if arg_bool(input, "c") || arg_bool(input, "d") {
        return "tab_closed".to_string();
    }
    if let Some(reason) = input
        .get("f")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        return reason.to_string();
    }
    if arg_bool(input, "t") {
        return "deadline".to_string();
    }
    if arg_bool(input, "i") {
        return "snapshot_failed".to_string();
    }
    "input_failed".to_string()
}

fn dialog_wait_message(input: &Map<String, Value>) -> String {
    let dialog = record_of(input.get("d"));
    if let Some(dialog) = dialog {
        let dialog_type = js_template_value(dialog.get("type"));
        if arg_bool(input, "o") {
            return format!(
                "An earlier action on this tab still waits for a page {dialog_type} dialog. Answer it first with handle_dialog, dialogId {}, then try again.",
                js_template_value(dialog.get("id"))
            );
        }
        let message = dialog.get("message").cloned().unwrap_or(Value::Null);
        let encoded = match message {
            Value::String(text) => {
                serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".to_string())
            }
            other => stringify(&other),
        };
        return format!(
            "An earlier action on this tab still waits for a page {dialog_type} dialog that only a person can answer: {encoded}. Ask the user to answer it, then read the tab again."
        );
    }
    "An earlier action on this tab did not finish, so this call did not run. Open the page in a new tab, or try again later.".to_string()
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let name = op.strip_prefix("browserLogic.").ok_or_else(invalid)?;
    let value = match name {
        "a" => {
            let value = input.get("v").unwrap_or(&Value::Null);
            match value.as_array() {
                Some(entries) if entries.iter().all(Value::is_string) => Value::Array(
                    entries
                        .iter()
                        .map(|entry| Value::String(entry.as_str().unwrap_or("").to_string()))
                        .collect(),
                ),
                _ => Value::Array(Vec::new()),
            }
        }
        "b" => input
            .get("v")
            .and_then(decode_pointer_point_js)
            .unwrap_or(Value::Null),
        "c" => match input.get("v").and_then(Value::as_str) {
            Some("left") => Value::String("left".to_string()),
            Some("middle") => Value::String("middle".to_string()),
            Some("right") => Value::String("right".to_string()),
            _ => Value::Null,
        },
        "d" => {
            let value = input.get("v").unwrap_or(&Value::Null);
            match value.as_object() {
                Some(record) => match (
                    record.get("sessionId").and_then(Value::as_str),
                    record.get("url").and_then(Value::as_str),
                ) {
                    (Some(session_id), Some(url)) => {
                        json!({ "sessionId": session_id, "url": url })
                    }
                    _ => Value::Null,
                },
                None => Value::Null,
            }
        }
        "e" => {
            let value = input.get("v").unwrap_or(&Value::Null);
            let Some(entries) = value.as_array() else {
                return value_result(json!([{}]));
            };
            let mut out = Vec::new();
            for entry in entries {
                let Some(record) = entry.as_object() else {
                    continue;
                };
                let mut item = Map::new();
                if let Some(session_id) = record.get("sessionId").and_then(Value::as_str) {
                    item.insert(
                        "sessionId".to_string(),
                        Value::String(session_id.to_string()),
                    );
                }
                if let Some(url) = record.get("url").and_then(Value::as_str) {
                    item.insert("url".to_string(), Value::String(url.to_string()));
                }
                if let Some(target_id) = record.get("targetId").and_then(Value::as_str) {
                    item.insert("targetId".to_string(), Value::String(target_id.to_string()));
                }
                out.push(Value::Object(item));
            }
            Value::Array(out)
        }
        "f" => {
            let value = input.get("v").unwrap_or(&Value::Null);
            let Some(record) = value.as_object() else {
                return value_result(Value::Null);
            };
            if !matches!(record.get("backendNodeId"), Some(Value::Number(_)))
                || !matches!(record.get("visibleText"), Some(Value::String(_)))
            {
                return value_result(Value::Null);
            }
            let Some(element) = record.get("element").and_then(Value::as_object) else {
                return value_result(Value::Null);
            };
            if !matches!(element.get("ref"), Some(Value::String(_)))
                || !matches!(element.get("role"), Some(Value::String(_)))
                || !matches!(element.get("tag"), Some(Value::String(_)))
            {
                return value_result(Value::Null);
            }
            let mut out = Map::new();
            out.insert(
                "backendNodeId".to_string(),
                record.get("backendNodeId").cloned().unwrap_or(Value::Null),
            );
            if let Some(target_id) = record.get("targetId").and_then(Value::as_str) {
                out.insert("targetId".to_string(), Value::String(target_id.to_string()));
            }
            out.insert("element".to_string(), Value::Object(element.clone()));
            out.insert(
                "visibleText".to_string(),
                record.get("visibleText").cloned().unwrap_or(Value::Null),
            );
            if record.get("drawnOnly") == Some(&Value::Bool(true)) {
                out.insert("drawnOnly".to_string(), Value::Bool(true));
            }
            if record.get("ownFrame") == Some(&Value::Bool(true)) {
                out.insert("ownFrame".to_string(), Value::Bool(true));
            }
            if matches!(record.get("unchangedSince"), Some(Value::Number(_))) {
                out.insert(
                    "unchangedSince".to_string(),
                    record.get("unchangedSince").cloned().unwrap_or(Value::Null),
                );
            }
            Value::Object(out)
        }
        "g" => {
            let fallback = input.get("f").cloned().unwrap_or(Value::Null);
            let value = input.get("v").unwrap_or(&Value::Null);
            let valid = value.as_object().is_some_and(|record| {
                matches!(record.get("width"), Some(Value::Number(_)))
                    && matches!(record.get("height"), Some(Value::Number(_)))
            });
            if !valid {
                fallback
            } else {
                let mut out = fallback.as_object().cloned().unwrap_or_default();
                if let Some(record) = value.as_object() {
                    out.insert(
                        "width".to_string(),
                        record.get("width").cloned().unwrap_or(Value::Null),
                    );
                    out.insert(
                        "height".to_string(),
                        record.get("height").cloned().unwrap_or(Value::Null),
                    );
                }
                Value::Object(out)
            }
        }
        "h" => {
            let value = input.get("v").unwrap_or(&Value::Null);
            let activation = value
                .get("activation")
                .and_then(decode_pointer_point_js)
                .unwrap_or_else(|| json!({ "x": 0, "y": 0 }));
            let mut steps = Vec::new();
            if let Some(entries) = value.get("steps").and_then(Value::as_array) {
                for item in entries {
                    if let Some(point) = decode_pointer_point_js(item) {
                        steps.push(point);
                    }
                }
            }
            json!({ "activation": activation, "steps": steps })
        }
        "i" => {
            let value = input.get("v").unwrap_or(&Value::Null);
            Value::Array(
                value
                    .as_array()
                    .map(|entries| {
                        entries
                            .iter()
                            .map(|entry| Value::Bool(entry == &Value::Bool(true)))
                            .collect()
                    })
                    .unwrap_or_default(),
            )
        }
        "j" => described_match_op(input),
        "k" => {
            let node = input
                .get("n")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            Value::String(fallback_role_node(&node))
        }
        "l" => {
            let node = input
                .get("n")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let ax = input.get("a").and_then(Value::as_object);
            let visible_text = arg_str(input, "v");
            let (role, name) = control_identity_fallback(&node, ax, visible_text);
            json!({ "role": role, "name": name })
        }
        "m" => {
            let tree = input.get("t").unwrap_or(&Value::Null);
            let limit = arg_f64(input, "l");
            Value::Array(
                snapshot_frame_contexts(tree, limit)
                    .into_iter()
                    .map(Value::String)
                    .collect(),
            )
        }
        "n" => {
            let result = input.get("r").unwrap_or(&Value::Null);
            let limit = arg_f64(input, "l");
            Value::Array(
                snapshot_collection_ids(result, limit)
                    .into_iter()
                    .map(Value::String)
                    .collect(),
            )
        }
        "o" => snapshot_page_summary_result(input),
        "p" => snapshot_focus_result(input),
        "q" => snapshot_candidate_texts(input),
        "r" => snapshot_candidates(input),
        "s" => snapshot_actionable_candidate(input),
        "t" => snapshot_actionable_filter(input),
        "u" => snapshot_text_result(input),
        "v" => snapshot_body(input),
        "w" => snapshot_retained_targets(input),
        "x" => {
            let (numbers, document_values) = parse_scrub_spec(input)?;
            let text = text_field(input, "t")?;
            Value::String(scrub_text_once(text, &numbers, &document_values))
        }
        "y" => {
            let (numbers, document_values) = parse_scrub_spec(input)?;
            let value = input.get("v").cloned().unwrap_or(Value::Null);
            scrub_json_value(&value, &numbers, &document_values)
        }
        "z" => dialog_tab_result(input)?,
        "A" => Value::String(dialog_wait_message(input)),
        "B" => site_recall_mark(input),
        "C" => status_scrub_texts(input),
        "D" => status_errors(input),
        "E" => fill_fields_result(input),
        "F" => Value::String(fill_fields_reason(input)),
        "G" => document_secret_forms(input)?,
        "H" => challenge_plan(input),
        "I" => secret_kinds(input),
        "J" => type_focused_plan(input),
        "K" => css_nth_plan(input),
        "L" => debugger_message_plan(input),
        "M" => navigation_event_plan(input),
        "U" => secret_enter_plan(input),
        "N" => action_success_diagnostic(input),
        "O" => action_error_diagnostic(input),
        "P" => action_dialog_diagnostic(input),
        "Q" => action_closed_result(input),
        "R" => Value::String(stuck_page_message(input)),
        "S" => Value::String(
            "Browser inspection is protected during authentication. Use takeover.".to_string(),
        ),
        "T" => Value::String(format!(
            "Browser {} timed out after its input reached the page. Check the page before you repeat the action.",
            arg_str(input, "a")
        )),
        _ => return Err(invalid()),
    };
    value_result(value)
}
