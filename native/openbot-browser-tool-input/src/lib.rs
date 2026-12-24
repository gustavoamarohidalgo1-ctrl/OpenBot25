use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const SECRET_TOOLS: [&str; 9] = [
    "submit_secret",
    "fill_card",
    "list_logins",
    "list_vault_items",
    "save_vault_item",
    "request_vault_item",
    "delete_vault_item",
    "request_link_payment",
    "request_near_payment",
];

const TARGET_TOOLS: [&str; 9] = [
    "click",
    "type",
    "press",
    "hover",
    "scroll",
    "select_option",
    "set_checked",
    "upload_files",
    "wait_for",
];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_ws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn js_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}

fn scan_ref(bytes: &[u8]) -> Option<usize> {
    let mut index = 0usize;
    let digits_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == digits_start || bytes.get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    let segment_start = index;
    while index < bytes.len() && bytes[index] != b':' && !is_ws(bytes[index]) {
        index += 1;
    }
    if index == segment_start || bytes.get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    let second_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == second_start {
        return None;
    }
    Some(index)
}

fn ref_matches(text: &str) -> bool {
    scan_ref(text.as_bytes()) == Some(text.len())
}

fn ref_line_prefix(text: &str) -> Option<String> {
    let end = scan_ref(text.as_bytes())?;
    if end < text.len() && is_ws(text.as_bytes()[end]) {
        Some(text[..end].to_string())
    } else {
        None
    }
}

fn first_digits(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == 0 {
        None
    } else {
        Some(text[..index].to_string())
    }
}

fn digits_number(digits: &str) -> Value {
    match digits.parse::<f64>() {
        Ok(number) => serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number),
        Err(_) => Value::Null,
    }
}

fn ref_target(reference: &str) -> Value {
    let mut target = Map::new();
    target.insert("kind".to_string(), Value::String("ref".to_string()));
    target.insert("ref".to_string(), Value::String(reference.to_string()));
    let revision = first_digits(reference).map_or(Value::Null, |digits| digits_number(&digits));
    target.insert("revision".to_string(), revision);
    Value::Object(target)
}

fn css_prefix(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if !text.starts_with("css") {
        return None;
    }
    let mut index = 3usize;
    if bytes.get(index) == Some(&b':') {
        index += 1;
    }
    let ws_start = index;
    while index < bytes.len() && is_ws(bytes[index]) {
        index += 1;
    }
    if index == ws_start || index >= bytes.len() {
        return None;
    }
    Some(text[index..].to_string())
}

fn role_line(text: &str) -> Option<(String, String)> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() && bytes[index].is_ascii_lowercase() {
        index += 1;
    }
    if index == 0 || bytes.get(index) != Some(&b' ') || bytes.get(index + 1) != Some(&b'"') {
        return None;
    }
    let role = text[..index].to_string();
    let content_start = index + 2;
    if bytes.len() < content_start + 2 || *bytes.last().unwrap() != b'"' {
        return None;
    }
    let content = &text[content_start..text.len() - 1];
    if content.bytes().any(|byte| byte == b'\n' || byte == b'\r') {
        return None;
    }
    Some((role, content.to_string()))
}

fn css_nth(text: &str) -> Option<(String, Value)> {
    let bytes = text.as_bytes();
    let mut search = 0usize;
    while search + 1 < bytes.len() {
        let offset = bytes[search..].windows(2).position(|window| window == b">>")?;
        let marker = search + offset;
        let mut index = marker + 2;
        while index < bytes.len() && is_ws(bytes[index]) {
            index += 1;
        }
        if text[index..].starts_with("nth=") {
            let digits_start = index + 4;
            let mut end = digits_start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > digits_start && end == bytes.len() {
                let mut capture_end = marker;
                while capture_end > 0 && is_ws(bytes[capture_end - 1]) {
                    capture_end -= 1;
                }
                if capture_end > 0 {
                    return Some((
                        text[..capture_end].to_string(),
                        digits_number(&text[digits_start..end]),
                    ));
                }
            }
        }
        search = marker + 2;
    }
    None
}

fn record_of(entries: Vec<(&str, Value)>) -> Value {
    let mut record = Map::new();
    for (key, value) in entries {
        record.insert(key.to_string(), value);
    }
    Value::Object(record)
}

fn target_form(value: &Value) -> Option<Value> {
    match value {
        Value::String(text) => {
            let trimmed = js_trim(text);
            if ref_matches(trimmed) {
                return Some(ref_target(trimmed));
            }
            if let Some(line) = ref_line_prefix(trimmed) {
                return Some(ref_target(&line));
            }
            if let Some(selector) = css_prefix(trimmed) {
                return Some(record_of(vec![
                    ("kind", Value::String("css".to_string())),
                    ("selector", Value::String(selector)),
                ]));
            }
            if let Some((role, name)) = role_line(trimmed) {
                return Some(record_of(vec![
                    ("kind", Value::String("role".to_string())),
                    ("role", Value::String(role)),
                    ("name", Value::String(name)),
                ]));
            }
            Some(record_of(vec![
                ("kind", Value::String("css".to_string())),
                ("selector", Value::String(trimmed.to_string())),
            ]))
        }
        Value::Object(record) => {
            let mut target = record.clone();
            if !target.contains_key("kind") {
                let ref_is_string = matches!(target.get("ref"), Some(Value::String(_)));
                if ref_is_string {
                    target.insert("kind".to_string(), Value::String("ref".to_string()));
                } else {
                    let selector = target.get("selector").cloned();
                    let css = target.get("css").cloned();
                    let candidate = match (&selector, &css) {
                        (Some(value), _) if !value.is_null() => Some(value.clone()),
                        (_, Some(value)) => Some(value.clone()),
                        _ => None,
                    };
                    if matches!(candidate, Some(Value::String(_))) {
                        let mut rest = Map::new();
                        for (key, entry) in &target {
                            if key != "css" && key != "selector" {
                                rest.insert(key.clone(), entry.clone());
                            }
                        }
                        rest.insert("kind".to_string(), Value::String("css".to_string()));
                        rest.insert("selector".to_string(), candidate.unwrap());
                        target = rest;
                    } else if matches!(target.get("role"), Some(Value::String(_))) {
                        target.insert("kind".to_string(), Value::String("role".to_string()));
                    } else if matches!(target.get("text"), Some(Value::String(_))) {
                        target.insert("kind".to_string(), Value::String("text".to_string()));
                    } else if target.get("x").is_some_and(Value::is_number)
                        && target.get("y").is_some_and(Value::is_number)
                    {
                        target.insert("kind".to_string(), Value::String("point".to_string()));
                    }
                }
            }
            if target.get("kind") == Some(&Value::String("ref".to_string()))
                && let Some(Value::String(reference)) = target.get("ref").cloned()
            {
                let trimmed = js_trim(&reference).to_string();
                let chosen = ref_line_prefix(&trimmed).unwrap_or(trimmed);
                if ref_matches(&chosen) {
                    let revision = match target.get("revision") {
                        Some(value) if !value.is_null() => value.clone(),
                        _ => first_digits(&chosen).map_or(Value::Null, |digits| digits_number(&digits)),
                    };
                    target.insert("ref".to_string(), Value::String(chosen));
                    target.insert("revision".to_string(), revision);
                }
            }
            if target.get("kind") == Some(&Value::String("role".to_string()))
                && let Some(Value::Object(name_record)) = target.get("name").cloned()
            {
                let name_value = name_record.get("name").cloned();
                let exact_value = name_record.get("exact").cloned();
                match name_value {
                    Some(value) => {
                        target.insert("name".to_string(), value);
                    }
                    None => {
                        target.remove("name");
                    }
                }
                if let Some(exact) = exact_value {
                    target.insert("exact".to_string(), exact);
                }
            }
            Some(Value::Object(target))
        }
        _ => None,
    }
}

fn repair_target(value: &Value) -> Option<Value> {
    let target = target_form(value)?;
    if let Value::Object(record) = &target
        && record.get("kind") == Some(&Value::String("css".to_string()))
        && let Some(Value::String(selector)) = record.get("selector")
        && !record.contains_key("nth")
    {
        let trimmed = js_trim(selector);
        if let Some((capture, nth)) = css_nth(trimmed) {
            let mut updated = record.clone();
            updated.insert("selector".to_string(), Value::String(capture));
            updated.insert("nth".to_string(), nth);
            return Some(Value::Object(updated));
        }
    }
    Some(target)
}

fn wait_state(state: &str) -> Option<&'static str> {
    match state {
        "networkidle" | "networkidle0" | "networkidle2" | "idle" | "quiet" => Some("dom-quiet"),
        "complete" => Some("load"),
        "interactive" => Some("domcontentloaded"),
        _ => None,
    }
}

fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { js_string(item) })
            .collect::<Vec<String>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn repair_fields(tool: &str, fields: &Map<String, Value>) -> Map<String, Value> {
    let mut args = fields.clone();
    if TARGET_TOOLS.contains(&tool)
        && !args.contains_key("target")
        && matches!(args.get("ref"), Some(Value::String(_)))
    {
        let reference = args.remove("ref");
        if let Some(value) = reference {
            args.insert("target".to_string(), value);
        }
    }
    for key in ["target", "source", "submitTarget"] {
        if let Some(value) = args.get(key).cloned() {
            let repaired = repair_target(&value).unwrap_or(value);
            args.insert(key.to_string(), repaired);
        }
    }
    match args.get("targets").cloned() {
        Some(Value::Array(items)) => {
            let mapped: Vec<Value> = items
                .iter()
                .map(|item| repair_target(item).unwrap_or_else(|| item.clone()))
                .collect();
            args.insert("targets".to_string(), Value::Array(mapped));
        }
        Some(Value::Object(records)) => {
            let mut mapped = Map::new();
            for (key, value) in &records {
                mapped.insert(
                    key.clone(),
                    repair_target(value).unwrap_or_else(|| value.clone()),
                );
            }
            args.insert("targets".to_string(), Value::Object(mapped));
        }
        _ => {}
    }
    if tool == "type" && !args.contains_key("mode") {
        let flag = match args.get("replace") {
            Some(value @ Value::Bool(_)) => Some(value.clone()),
            _ => args.get("clear").cloned(),
        };
        if let Some(Value::Bool(replace)) = flag {
            let mut rest = Map::new();
            for (key, value) in &args {
                if key != "replace" && key != "clear" {
                    rest.insert(key.clone(), value.clone());
                }
            }
            rest.insert(
                "mode".to_string(),
                Value::String(if replace { "replace" } else { "append" }.to_string()),
            );
            args = rest;
        }
    }
    if tool == "wait_for" {
        args.remove("snapshot");
        let state = args.remove("state");
        let condition = args.remove("condition");
        let redundant = matches!(&condition, Some(Value::String(name)) if args.contains_key(name));
        let mut rest = args.clone();
        if !redundant && let Some(value) = condition.clone() {
            rest.insert("condition".to_string(), value);
        }
        let mapped: Option<Value> = match &state {
            Some(Value::String(text)) => Some(match wait_state(text) {
                Some(mapped_text) => Value::String(mapped_text.to_string()),
                None => Value::String(text.clone()),
            }),
            other => other.clone(),
        };
        let mapped_text = mapped.as_ref().map(js_string);
        let keep = mapped.is_some()
            && !(rest.contains_key("target")
                && matches!(mapped_text.as_deref(), Some("visible") | Some("attached")));
        if keep {
            rest.insert("state".to_string(), mapped.unwrap());
        }
        args = rest;
    }
    if tool == "fill_fields" && let Some(Value::Array(fields)) = args.get("fields").cloned() {
        let mut list: Vec<Value> = Vec::new();
        for field in &fields {
            let mut converted = None;
            if let Value::Object(record) = field
                && !record.contains_key("text")
                && let Some(Value::String(text)) = record.get("value")
            {
                let mut rest = Map::new();
                for (key, value) in record {
                    if key != "value" {
                        rest.insert(key.clone(), value.clone());
                    }
                }
                rest.insert("text".to_string(), Value::String(text.clone()));
                converted = Some(Value::Object(rest));
            }
            list.push(converted.unwrap_or_else(|| field.clone()));
        }
        args.insert("fields".to_string(), Value::Array(list.clone()));
        if !args.contains_key("revision") {
            let mut distinct: Vec<Option<String>> = Vec::new();
            for field in &list {
                let value = match field {
                    Value::Object(record) => match record.get("ref") {
                        Some(Value::String(reference)) if ref_matches(reference) => {
                            first_digits(reference)
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if !distinct.contains(&value) {
                    distinct.push(value);
                }
            }
            if distinct.len() == 1 && let Some(Some(digits)) = distinct.first() {
                args.insert("revision".to_string(), digits_number(digits));
            }
        }
    }
    args
}

fn snake_camel(key: &str) -> String {
    let bytes = key.as_bytes();
    let mut result = String::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'_' && index + 1 < bytes.len() && bytes[index + 1].is_ascii_lowercase() {
            result.push(bytes[index + 1].to_ascii_uppercase() as char);
            index += 2;
        } else {
            result.push(bytes[index] as char);
            index += 1;
        }
    }
    result
}

fn repair_tool_input(tool: &str, value: &Value) -> Value {
    let Value::Object(record) = value else {
        return value.clone();
    };
    if SECRET_TOOLS.contains(&tool) {
        return value.clone();
    }
    let mut args = record.clone();
    let wrapped = args.get("arguments").cloned();
    if let Some(Value::Object(wrapped_record)) = wrapped {
        let name_ok = match args.get("name") {
            Some(Value::String(name)) => {
                name == tool || name.ends_with(&format!(".{tool}"))
            }
            _ => false,
        };
        let keys_ok = args
            .keys()
            .all(|key| matches!(key.as_str(), "name" | "tool" | "arguments"));
        if name_ok && keys_ok {
            args = wrapped_record;
        }
    }
    if args.keys().any(|key| key.contains('_')) {
        let original = args.clone();
        let mut converted = Map::new();
        for (key, entry) in &original {
            let camel = snake_camel(key);
            let new_key = if camel != *key && !original.contains_key(&camel) {
                camel
            } else {
                key.clone()
            };
            converted.insert(new_key, entry.clone());
        }
        args = converted;
    }
    if tool == "open" {
        args.remove("tabId");
    }
    Value::Object(repair_fields(tool, &args))
}

fn repair_step(step: &Map<String, Value>) -> Value {
    match step.get("action") {
        Some(Value::String(action)) => Value::Object(repair_fields(action, step)),
        _ => Value::Object(step.clone()),
    }
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn tool_input_op(request: &Value) -> Result<Value, String> {
    let tool = required_string(request, "tool")?;
    let value = request.get("value").cloned().ok_or_else(invalid)?;
    let mut result = Map::new();
    result.insert("value".to_string(), repair_tool_input(&tool, &value));
    Ok(Value::Object(result))
}

fn step_op(request: &Value) -> Result<Value, String> {
    let step = match request.get("step") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let mut result = Map::new();
    result.insert("value".to_string(), repair_step(&step));
    Ok(Value::Object(result))
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bt_is_ref(text: &str) -> bool {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 3 {
        return false;
    }
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    digits(parts[0])
        && !parts[1].is_empty()
        && !parts[1].chars().any(|character| character.is_whitespace())
        && digits(parts[2])
}

fn bt_ref_line_prefix(text: &str) -> Option<String> {
    let end = text.find(|character: char| character.is_whitespace())?;
    let prefix = &text[..end];
    if bt_is_ref(prefix) {
        Some(prefix.to_string())
    } else {
        None
    }
}

fn bt_css_prefix(text: &str) -> Option<String> {
    let rest = text.strip_prefix("css")?;
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let ws_len = rest.len() - rest.trim_start().len();
    if ws_len == 0 {
        return None;
    }
    let capture = &rest[ws_len..];
    if !capture.is_empty() {
        return Some(capture.to_string());
    }
    if ws_len >= 2 {
        return Some(rest[ws_len - 1..].to_string());
    }
    None
}

fn bt_role_line(text: &str) -> Option<(String, String)> {
    let space = text.find(' ')?;
    let head = &text[..space];
    if head.is_empty() || !head.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return None;
    }
    let rest = &text[space + 1..];
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    if inner.is_empty() || inner.contains('\n') {
        return None;
    }
    Some((head.to_string(), inner.to_string()))
}

fn bt_ref_revision(reference: &str) -> Value {
    let head = reference.split(':').next().unwrap_or("");
    match head.parse::<i64>() {
        Ok(number) => Value::from(number),
        Err(_) => head.parse::<f64>().map(Value::from).unwrap_or(Value::Null),
    }
}

fn bt_ref_target(reference: &str) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("ref".to_string()));
    out.insert("ref".to_string(), Value::String(reference.to_string()));
    out.insert("revision".to_string(), bt_ref_revision(reference));
    Value::Object(out)
}

fn bt_target_form(value: &Value) -> Option<Value> {
    if let Some(text) = value.as_str() {
        let text = text.trim();
        if bt_is_ref(text) {
            return Some(bt_ref_target(text));
        }
        if let Some(line) = bt_ref_line_prefix(text) {
            return Some(bt_ref_target(&line));
        }
        if let Some(css) = bt_css_prefix(text) {
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String("css".to_string()));
            out.insert("selector".to_string(), Value::String(css));
            return Some(Value::Object(out));
        }
        if let Some((role, name)) = bt_role_line(text) {
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String("role".to_string()));
            out.insert("role".to_string(), Value::String(role));
            out.insert("name".to_string(), Value::String(name));
            return Some(Value::Object(out));
        }
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("css".to_string()));
        out.insert("selector".to_string(), Value::String(text.to_string()));
        return Some(Value::Object(out));
    }
    let record = value.as_object()?;
    let mut target = record.clone();
    let text_of = |entry: &Map<String, Value>, key: &str| -> Option<String> {
        entry.get(key).and_then(Value::as_str).map(|text| text.to_string())
    };
    if !target.contains_key("kind") {
        if text_of(&target, "ref").is_some() {
            target.insert("kind".to_string(), Value::String("ref".to_string()));
        } else if text_of(&target, "selector").is_some() || text_of(&target, "css").is_some() {
            let selector = text_of(&target, "selector").or_else(|| text_of(&target, "css")).unwrap_or_default();
            let mut rest = Map::new();
            for (key, entry) in target.iter() {
                if key != "css" && key != "selector" {
                    rest.insert(key.clone(), entry.clone());
                }
            }
            rest.insert("kind".to_string(), Value::String("css".to_string()));
            rest.insert("selector".to_string(), Value::String(selector));
            target = rest;
        } else if text_of(&target, "role").is_some() {
            target.insert("kind".to_string(), Value::String("role".to_string()));
        } else if text_of(&target, "text").is_some() {
            target.insert("kind".to_string(), Value::String("text".to_string()));
        } else if target.get("x").and_then(Value::as_f64).is_some()
            && target.get("y").and_then(Value::as_f64).is_some()
        {
            target.insert("kind".to_string(), Value::String("point".to_string()));
        }
    }
    if target.get("kind").and_then(Value::as_str) == Some("ref") {
        if let Some(raw_ref) = text_of(&target, "ref") {
            let trimmed = raw_ref.trim();
            let resolved = bt_ref_line_prefix(trimmed).unwrap_or_else(|| trimmed.to_string());
            if bt_is_ref(&resolved) {
                target.insert("ref".to_string(), Value::String(resolved.clone()));
                let has_revision = target.get("revision").map_or(false, |entry| !entry.is_null());
                if !has_revision {
                    target.insert("revision".to_string(), bt_ref_revision(&resolved));
                }
            }
        }
    }
    if target.get("kind").and_then(Value::as_str) == Some("role") {
        let name_record = target.get("name").and_then(Value::as_object).cloned();
        if let Some(name_record) = name_record {
            let name_value = name_record.get("name").cloned().unwrap_or(Value::Null);
            target.insert("name".to_string(), name_value);
            if let Some(exact) = name_record.get("exact") {
                target.insert("exact".to_string(), exact.clone());
            }
        }
    }
    Some(Value::Object(target))
}

fn bt_css_nth(selector: &str) -> Option<(String, i64)> {
    let text = selector.trim();
    let mut search_from = 0usize;
    while let Some(pos) = text[search_from..].find(">>") {
        let at = search_from + pos;
        let after = text[at + 2..].trim_start();
        if let Some(digits) = after.strip_prefix("nth=") {
            if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
                let prefix = text[..at].trim_end();
                if !prefix.is_empty() {
                    if let Ok(number) = digits.parse::<i64>() {
                        return Some((prefix.to_string(), number));
                    }
                }
            }
        }
        search_from = at + 2;
    }
    None
}

fn bt_op_target_form(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let target = bt_target_form(&value);
    let mut out = Map::new();
    out.insert(
        "value".to_string(),
        target.unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn bt_op_repair_target(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let mut target = bt_target_form(&value);
    if let Some(record) = target.as_ref().and_then(Value::as_object) {
        let is_css = record.get("kind").and_then(Value::as_str) == Some("css");
        let has_nth = record.contains_key("nth");
        if is_css && !has_nth {
            if let Some(selector) = record.get("selector").and_then(Value::as_str).map(|text| text.to_string()) {
                if let Some((prefix, nth)) = bt_css_nth(&selector) {
                    let mut next = record.clone();
                    next.insert("selector".to_string(), Value::String(prefix));
                    next.insert("nth".to_string(), Value::from(nth));
                    target = Some(Value::Object(next));
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "value".to_string(),
        target.unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "targetForm" => bt_op_target_form(&request),
        "repairTarget" => bt_op_repair_target(&request),
        "repairToolInput" => tool_input_op(&request),
        "repairStep" => step_op(&request),
        "repairFields" => {
            let tool = field_str(&request, "tool").ok_or_else(invalid)?;
            let fields = request
                .get("fields")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Object(repair_fields(tool, fields)));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_tool_input_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_tool_input_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
