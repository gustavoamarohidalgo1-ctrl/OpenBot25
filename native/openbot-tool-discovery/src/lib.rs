use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const READY_SEARCH_RESULTS: usize = 3;

#[derive(Clone)]
struct Entry {
    name: String,
    namespace: String,
    tool: String,
    description: String,
}







fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn parse_entries(request: &Value) -> Result<Vec<Entry>, String> {
    let values = request.get("entries").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    values
        .iter()
        .map(|value| {
            Ok(Entry {
                name: field_str(value, "name").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
                namespace: field_str(value, "namespace").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
                tool: field_str(value, "tool").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
                description: field_str(value, "description").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
            })
        })
        .collect()
}

fn discover(request: &Value) -> Result<Value, String> {
    let entries = parse_entries(request)?;
    let queries: Vec<String> = request
        .get("queries")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(|| "invalidRequest".to_string()))
        .collect::<Result<_, _>>()?;
    let terms: Vec<String> = request
        .get("terms")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(|| "invalidRequest".to_string()))
        .collect::<Result<_, _>>()?;
    let term_set: BTreeSet<&str> = terms.iter().map(String::as_str).collect();
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(5).max(0) as usize;
    let openbot_namespace = field_str(request, "openbotNamespace").unwrap_or("");
    let browser_namespace = field_str(request, "browserNamespace").unwrap_or("");
    let browser_script_name = field_str(request, "browserScriptName").unwrap_or("");

    #[derive(Clone)]
    struct Scored {
        index: usize,
        exact: bool,
        strong: bool,
        score: i64,
    }

    let mut matches: Vec<Scored> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let name_words: BTreeSet<String> = words(&entry.name).into_iter().collect();
        let description_words: BTreeSet<String> = words(&entry.description).into_iter().collect();
        let exact = queries.iter().any(|query| query == &entry.name || query == &entry.tool);
        let strong = exact || words(&entry.tool).iter().all(|word| term_set.contains(word.as_str()));
        let score: i64 = terms
            .iter()
            .map(|term| {
                if name_words.contains(term) {
                    3
                } else if description_words.contains(term) {
                    1
                } else {
                    0
                }
            })
            .sum();
        if exact || score > 0 {
            matches.push(Scored { index, exact, strong, score });
        }
    }
    matches.sort_by(|left, right| {
        right
            .exact
            .cmp(&left.exact)
            .then_with(|| right.score.cmp(&left.score))
            .then_with(|| left.index.cmp(&right.index))
    });
    let mut found: Vec<(usize, bool)> = matches.iter().take(limit).map(|scored| (scored.index, scored.strong)).collect();
    let mut ready: Vec<usize> = found
        .iter()
        .filter(|(_, strong)| *strong)
        .take(READY_SEARCH_RESULTS)
        .map(|(index, _)| *index)
        .collect();

    let workflow_search = terms.iter().any(|term| term == "workflow" || term == "workflows");
    let canvas_search = terms.iter().any(|term| term == "canvas" || term == "canvases");
    if workflow_search {
        ready.retain(|index| matches.iter().any(|scored| scored.index == *index && scored.exact));
    }
    if workflow_search || canvas_search {
        for (index, entry) in entries.iter().enumerate() {
            let is_workflow = entry.namespace == openbot_namespace
                && words(&entry.tool).iter().any(|word| word == "workflow" || word == "workflows");
            if is_workflow {
                if !found.iter().any(|(found_index, _)| *found_index == index) {
                    found.push((index, true));
                }
                if !ready.contains(&index) {
                    ready.push(index);
                }
            }
        }
    }
    if ready.iter().any(|index| entries[*index].namespace == browser_namespace) {
        let script_index = entries
            .iter()
            .position(|entry| entry.name == browser_script_name)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if !found.iter().any(|(found_index, _)| *found_index == script_index) {
            found.push((script_index, true));
        }
        if !ready.contains(&script_index) {
            ready.push(script_index);
        }
    }

    let found_values: Vec<Value> = found
        .into_iter()
        .map(|(index, strong)| {
            let mut entry = Map::new();
            entry.insert("index".to_string(), Value::Number(index.into()));
            entry.insert("strong".to_string(), Value::Bool(strong));
            Value::Object(entry)
        })
        .collect();
    let mut result = Map::new();
    result.insert("found".to_string(), Value::Array(found_values));
    result.insert("ready".to_string(), Value::Array(ready.into_iter().map(|index| Value::Number(index.into())).collect()));
    Ok(Value::Object(result))
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn is_json_escape(unit: Option<u16>) -> bool {
    matches!(unit, Some(34 | 92 | 47 | 98 | 102 | 110 | 114 | 116))
}

fn is_path_escape(unit: Option<u16>) -> bool {
    matches!(unit, Some(98 | 102 | 110 | 114 | 116))
}

fn starts_unicode_escape(units: &[u16], index: usize) -> bool {
    if units.get(index + 1) != Some(&117) {
        return false;
    }
    let slice = &units[index + 2..usize::min(index + 6, units.len())];
    slice.len() == 4
        && slice.iter().all(|unit| {
            char::from_u32(u32::from(*unit)).is_some_and(|ch| ch.is_ascii_hexdigit())
        })
}

fn path_word(units: &[u16], start: usize) -> (usize, bool) {
    let mut index = start;
    let mut path = false;
    while index < units.len() {
        let unit = units[index];
        let ch = char::from_u32(u32::from(unit));
        if unit == 34 || ch.is_some_and(is_js_whitespace) {
            break;
        }
        if unit == 92 {
            let next = units.get(index + 1).copied();
            if next == Some(92) || (!is_json_escape(next) && !starts_unicode_escape(units, index)) {
                path = true;
            }
            index += 1;
        }
        index += 1;
    }
    (index, path)
}

fn repair_json_text(units: &[u16]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut in_string = false;
    let mut word_end = 0usize;
    let mut word_path = false;
    let mut index = 0usize;
    while index < units.len() {
        let unit = units[index];
        if unit == 34 {
            in_string = !in_string;
        }
        if in_string && index >= word_end {
            let (end, path) = path_word(units, index);
            word_end = end;
            word_path = path;
        }
        if !in_string || unit == 34 {
            out.push(unit);
        } else if unit == 92 {
            let next = units.get(index + 1).copied();
            let path_escape = word_path && is_path_escape(next);
            if !path_escape && (is_json_escape(next) || starts_unicode_escape(units, index)) {
                out.push(unit);
                if let Some(next_unit) = next {
                    out.push(next_unit);
                    index += 1;
                }
            } else {
                out.push(92);
                out.push(92);
            }
        } else if unit < 0x20 {
            let hex = format!("\\u{:04x}", unit);
            out.extend(hex.encode_utf16());
        } else {
            out.push(unit);
        }
        index += 1;
    }
    out
}

fn trimmed_closer_candidates(text: &str) -> Vec<Vec<u16>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut end = units.len();
    while end > 0 {
        let unit = units[end - 1];
        let ch = char::from_u32(u32::from(unit));
        if ch.is_some_and(is_js_whitespace) {
            end -= 1;
        } else {
            break;
        }
    }
    let trimmed = &units[..end];
    let mut closers = 0usize;
    while closers < 3 && closers < trimmed.len() {
        let unit = trimmed[trimmed.len() - 1 - closers];
        let ch = char::from_u32(u32::from(unit));
        if unit == 34 || unit == 125 || ch.is_some_and(is_js_whitespace) {
            closers += 1;
        } else {
            break;
        }
    }
    let mut candidates = Vec::new();
    for drop in 0..closers {
        candidates.push(trimmed[..trimmed.len() - drop - 1].to_vec());
    }
    candidates
}

fn decode_arguments_text(text: &str) -> Option<Value> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let repaired = repair_json_text(&units);
    let trimmed_variants = trimmed_closer_candidates(text);
    let mut candidates: Vec<String> = vec![
        text.to_string(),
        String::from_utf16_lossy(&repaired),
    ];
    for variant in &trimmed_variants {
        candidates.push(String::from_utf16_lossy(variant));
    }
    for variant in &trimmed_variants {
        candidates.push(String::from_utf16_lossy(&repair_json_text(variant)));
    }
    for candidate in candidates {
        if let Ok(value) = serde_json::from_str::<Value>(&candidate)
            && value.is_object()
        {
            return Some(value);
        }
    }
    None
}

fn call_arguments(request: &Value) -> Result<Value, String> {
    let present = request
        .get("sentPresent")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Map::new();
    if !present {
        out.insert("arguments".to_string(), Value::Object(Map::new()));
        return Ok(Value::Object(out));
    }
    let sent = request.get("sent").ok_or_else(|| "invalidRequest".to_string())?;
    match sent {
        Value::Null => {
            out.insert("arguments".to_string(), Value::Object(Map::new()));
        }
        Value::String(text) => {
            let trimmed = text.trim_matches(is_js_whitespace);
            if trimmed.is_empty() || trimmed == "null" {
                out.insert("arguments".to_string(), Value::Object(Map::new()));
            } else {
                match decode_arguments_text(text) {
                    Some(value) => {
                        out.insert("arguments".to_string(), value);
                    }
                    None => {
                        out.insert("arguments".to_string(), Value::Null);
                    }
                }
            }
        }
        Value::Object(_) => {
            out.insert("arguments".to_string(), sent.clone());
        }
        _ => {
            out.insert("arguments".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(out))
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn qualified_tool_name(name: &str) -> String {
    let trimmed = js_trim(name);
    let body = trimmed.strip_prefix("mcp__").unwrap_or(trimmed);
    let bytes = body.as_bytes();
    let mut search_from = 0usize;
    while search_from + 1 < bytes.len() {
        if bytes[search_from] == b'_' && bytes[search_from + 1] == b'_' {
            let prefix = &body[..search_from];
            let suffix = &body[search_from + 2..];
            let valid = |text: &str| {
                !text.is_empty()
                    && text
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            };
            if valid(prefix) && valid(suffix) {
                return format!("{}.{}", prefix, suffix);
            }
        }
        search_from += 1;
    }
    trimmed.to_string()
}

fn is_discovery_tool(name: &str) -> bool {
    let qualified = qualified_tool_name(name);
    qualified == "openbot.tool_search"
        || qualified == "openbot.tool_describe"
        || qualified == "openbot.tool_call"
}

fn names_in_search(request: &Value) -> Result<Value, String> {
    let tool = request
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let names = request
        .get("names")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Map::new();
    if tool != "tool_search" {
        out.insert("names".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(out));
    }
    let Some(arguments) = request.get("arguments").and_then(Value::as_object) else {
        out.insert("names".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(out));
    };
    for key in arguments.keys() {
        if key != "queries" && key != "query" && key != "limit" {
            out.insert("names".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        }
    }
    let mut queries: Vec<String> = Vec::new();
    if let Some(raw_queries) = arguments.get("queries") {
        let Some(items) = raw_queries.as_array() else {
            out.insert("names".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        };
        if items.is_empty() || items.len() > 10 {
            out.insert("names".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        }
        for item in items {
            let Some(text) = item.as_str() else {
                out.insert("names".to_string(), Value::Array(Vec::new()));
                return Ok(Value::Object(out));
            };
            let trimmed = js_trim(text);
            if trimmed.is_empty() || utf16_len(trimmed) > 200 {
                out.insert("names".to_string(), Value::Array(Vec::new()));
                return Ok(Value::Object(out));
            }
            queries.push(trimmed.to_lowercase());
        }
    }
    if let Some(raw_query) = arguments.get("query") {
        let Some(text) = raw_query.as_str() else {
            out.insert("names".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        };
        let trimmed = js_trim(text);
        if trimmed.is_empty() || utf16_len(trimmed) > 200 {
            out.insert("names".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        }
        queries.push(trimmed.to_lowercase());
    }
    if queries.is_empty() {
        out.insert("names".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(out));
    }
    if let Some(raw_limit) = arguments.get("limit") {
        let valid_limit = raw_limit
            .as_f64()
            .is_some_and(|number| number.fract() == 0.0 && (1.0..=10.0).contains(&number));
        if !valid_limit {
            out.insert("names".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        }
    }
    let terms: BTreeSet<String> = queries.iter().flat_map(|query| words(query)).collect();
    let filtered: Vec<Value> = names
        .iter()
        .filter(|name| {
            let Some(text) = name.as_str() else {
                return false;
            };
            let name_words = words(text);
            !name_words.is_empty() && name_words.iter().all(|word| terms.contains(word))
        })
        .cloned()
        .collect();
    out.insert("names".to_string(), Value::Array(filtered));
    Ok(Value::Object(out))
}

fn td_path_word(text: &str, start: i64) -> (i64, bool) {
    let chars: Vec<char> = text.chars().collect();
    let json_escapes = |ch: char| matches!(ch, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't');
    let starts_unicode_escape = |index: usize| -> bool {
        if chars.get(index + 1) != Some(&'u') {
            return false;
        }
        let slice: String = chars.iter().skip(index + 2).take(4).collect();
        slice.len() == 4 && slice.chars().all(|ch| ch.is_ascii_hexdigit())
    };
    let mut index = start.max(0) as usize;
    let mut path = false;
    while index < chars.len() && !chars[index].is_whitespace() && chars[index] != '"' {
        if chars[index] == '\\' {
            let next = chars.get(index + 1).copied().unwrap_or('\0');
            if next == '\\' || (!json_escapes(next) && !starts_unicode_escape(index)) {
                path = true;
            }
            index += 1;
        }
        index += 1;
    }
    (index as i64, path)
}

fn td_op_path_word(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let start = record.get("start").and_then(Value::as_i64).unwrap_or(0);
    let (end, path) = td_path_word(text, start);
    let mut out = Map::new();
    out.insert("end".to_string(), Value::from(end));
    out.insert("path".to_string(), Value::Bool(path));
    Ok(Value::Object(out))
}

fn td_op_decode_arguments_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let repaired = record.get("repaired").and_then(Value::as_str).unwrap_or("").to_string();
    let trimmed: Vec<String> = match record.get("trimmed") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let trimmed_repaired: Vec<String> = match record.get("trimmedRepaired") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let mut candidates: Vec<String> = vec![text, repaired];
    candidates.extend(trimmed.iter().cloned());
    candidates.extend(trimmed_repaired.iter().cloned());
    for candidate in &candidates {
        if let Ok(value) = serde_json::from_str::<Value>(candidate) {
            if value.is_object() {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::String(value.to_string()));
                return Ok(Value::Object(result));
            }
            return Ok({
                let mut result = Map::new();
                result.insert("value".to_string(), Value::String("null".to_string()));
                Value::Object(result)
            });
        }
    }
    Ok({
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String("null".to_string()));
        Value::Object(result)
    })
}

fn td2_op_browser_tools_primer(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("call".to_string(), record.get("callNote").cloned().unwrap_or(Value::Null));
    out.insert("tools".to_string(), record.get("tools").cloned().unwrap_or(Value::Array(Vec::new())));
    out.insert(
        "guidance".to_string(),
        record.get("guidance").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
    Ok(Value::Object(result))
}

fn td_op_unknown_tool_names_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    if let Some(text) = record.get("otherText").and_then(Value::as_str)
        && !text.is_empty()
    {
        parts.push(text.to_string());
    }
    if let Some(text) = record.get("discoveryText").and_then(Value::as_str)
        && !text.is_empty()
    {
        parts.push(text.to_string());
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(parts.join(" ")));
    Ok(Value::Object(result))
}

fn td3_value_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn td3_bool(request: &Value, key: &str) -> bool {
    request.get(key) == Some(&Value::Bool(true))
}

fn td3_text(request: &Value, key: &str) -> String {
    request.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn td_op_refused_call_text(request: &Value) -> Result<Value, String> {
    if !td3_bool(request, "success") {
        if td3_bool(request, "hasUnrecognizedKeys") {
            return td3_value_result(td3_text(request, "envelopeKeysText"));
        }
        if td3_bool(request, "hasCustom") {
            return td3_value_result(td3_text(request, "missingNameText"));
        }
        if td3_bool(request, "hasArgumentsIssue") {
            return td3_value_result(td3_text(request, "argumentsText"));
        }
        return td3_value_result("null".to_string());
    }
    let match_count = request.get("matchCount").and_then(Value::as_i64).unwrap_or(0);
    let has_match = request.get("matchName").is_some_and(Value::is_string);
    if has_match && match_count == 1 {
        return td3_value_result(td3_text(request, "suggestText"));
    }
    td3_value_result(td3_text(request, "unknownText"))
}

fn td_op_resolve_deferred(request: &Value) -> Result<Value, String> {
    if !td3_bool(request, "ok") {
        return td3_value_result("null".to_string());
    }
    let mut params = request.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    params.insert(
        "namespace".to_string(),
        Value::String(td3_text(request, "namespace")),
    );
    params.insert("tool".to_string(), Value::String(td3_text(request, "tool")));
    params.insert(
        "arguments".to_string(),
        request.get("args").cloned().unwrap_or(Value::Null),
    );
    td3_value_result(Value::Object(params).to_string())
}

fn td_op_deferred_null_value(request: &Value) -> Result<Value, String> {
    if !td3_bool(request, "entryFound") || !td3_bool(request, "argsIsRecord") {
        return td3_value_result("null".to_string());
    }
    match request.get("pathsText").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => td3_value_result(td3_text(request, "errorText")),
        _ => td3_value_result("null".to_string()),
    }
}

fn td_op_deferred_call(request: &Value) -> Result<Value, String> {
    if !td3_bool(request, "ok") {
        return td3_value_result("null".to_string());
    }
    let mut out = Map::new();
    out.insert("name".to_string(), Value::String(td3_text(request, "name")));
    out.insert(
        "arguments".to_string(),
        request.get("arguments").cloned().unwrap_or(Value::Null),
    );
    td3_value_result(Value::Object(out).to_string())
}

fn td_op_search_terms_from_params(request: &Value) -> Result<Value, String> {
    if !td3_bool(request, "success") {
        return td3_value_result("null".to_string());
    }
    let queries_raw = request
        .get("queries")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut queries: Vec<String> = Vec::new();
    for item in queries_raw {
        let text = item.as_str().ok_or_else(|| "invalidRequest".to_string())?;
        queries.push(text.to_lowercase());
    }
    match request.get("query") {
        Some(Value::String(text)) => queries.push(text.to_lowercase()),
        Some(Value::Null) | None => {}
        Some(_) => return Err("invalidRequest".to_string()),
    }
    let mut terms: Vec<String> = Vec::new();
    for query in &queries {
        for word in words(query) {
            if !terms.contains(&word) {
                terms.push(word);
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "queries".to_string(),
        Value::Array(queries.into_iter().map(Value::String).collect()),
    );
    out.insert(
        "terms".to_string(),
        Value::Array(terms.into_iter().map(Value::String).collect()),
    );
    out.insert("limit".to_string(), request.get("limit").cloned().unwrap_or(Value::Null));
    td3_value_result(Value::Object(out).to_string())
}

fn td_op_search_terms(request: &Value) -> Result<Value, String> {
    if !td3_bool(request, "success") {
        return td3_value_result("null".to_string());
    }
    let mut out = Map::new();
    out.insert(
        "queries".to_string(),
        request.get("queries").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert(
        "terms".to_string(),
        request.get("terms").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert(
        "limit".to_string(),
        request.get("limit").cloned().unwrap_or(Value::Null),
    );
    td3_value_result(Value::Object(out).to_string())
}

fn td_op_deferred_call_arguments(request: &Value) -> Result<Value, String> {
    if td3_bool(request, "isDiscovery") {
        return td3_value_result(td3_text(request, "discoveryText"));
    }
    let error = match request.get("errorText") {
        Some(Value::String(text)) => text.clone(),
        _ => return td3_value_result("null".to_string()),
    };
    if td3_bool(request, "namedInCatalog") {
        return td3_value_result(error);
    }
    match request.get("noteText").and_then(Value::as_str) {
        Some(note) if !note.is_empty() => td3_value_result(format!("{} {}", error, note)),
        _ => td3_value_result(error),
    }
}

fn td_op_without_repeated_envelope(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut result = Map::new();
    if record.get("sentNull") == Some(&Value::Bool(true)) {
        result.insert("value".to_string(), Value::String("null".to_string()));
        return Ok(Value::Object(result));
    }
    let keys_len = record.get("keysLen").and_then(Value::as_i64).unwrap_or(0);
    let repeated = record.get("outerName").is_some_and(Value::is_string)
        && record.get("innerName").is_some_and(Value::is_string)
        && record.get("qualifiedInner") == record.get("qualifiedOuter");
    let chosen = if repeated && keys_len == 2 && record.get("hasArguments") == Some(&Value::Bool(true)) {
        record.get("sentArguments").cloned().unwrap_or(Value::Null)
    } else {
        record.get("sent").cloned().unwrap_or(Value::Null)
    };
    result.insert("value".to_string(), Value::String(chosen.to_string()));
    Ok(Value::Object(result))
}

fn td_op_mcp_catalog_tools(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let entries = record.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut pairs: Vec<Value> = Vec::new();
    for entry in &entries {
        let text_of = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let mut schema = entry.get("inputSchema").and_then(Value::as_object).cloned().unwrap_or_default();
        schema.insert("type".to_string(), Value::String("object".to_string()));
        let guidance = text_of("guidance");
        if !guidance.is_empty() {
            schema.insert("description".to_string(), Value::String(guidance));
        }
        let mut tool = Map::new();
        tool.insert("type".to_string(), Value::String("function".to_string()));
        tool.insert("name".to_string(), Value::String(text_of("tool")));
        tool.insert("description".to_string(), Value::String(text_of("description")));
        tool.insert("inputSchema".to_string(), Value::Object(schema));
        pairs.push(Value::Array(vec![
            Value::String(text_of("name")),
            Value::Object(tool),
        ]));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(pairs));
    Ok(Value::Object(result))
}

fn td_op_tool_definitions(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out: Vec<Value> = record.get("included").and_then(Value::as_array).cloned().unwrap_or_default();
    let push_tool = |out: &mut Vec<Value>, name: &str, description: String, shape: Value| {
        let mut entry = Map::new();
        entry.insert("name".to_string(), Value::String(name.to_string()));
        entry.insert("description".to_string(), Value::String(description));
        entry.insert("shape".to_string(), shape);
        out.push(Value::Object(entry));
    };
    push_tool(
        &mut out,
        "tool_search",
        format!(
            "{} Catalog: {}",
            record.get("searchDescription").and_then(Value::as_str).unwrap_or(""),
            record.get("catalogNames").and_then(Value::as_str).unwrap_or("")
        ),
        record.get("searchShape").cloned().unwrap_or(Value::Null),
    );
    push_tool(
        &mut out,
        "tool_describe",
        record.get("describeDescription").and_then(Value::as_str).unwrap_or("").to_string(),
        record.get("describeShape").cloned().unwrap_or(Value::Null),
    );
    push_tool(
        &mut out,
        "tool_call",
        record.get("callDescription").and_then(Value::as_str).unwrap_or("").to_string(),
        record.get("callShape").cloned().unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn protocol_qualified_attempt(text: &str) -> Option<String> {
    let allowed = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
    for (index, _) in text.match_indices("__") {
        let prefix = &text[..index];
        let suffix = &text[index + 2..];
        if !prefix.is_empty() && !suffix.is_empty() && prefix.chars().all(allowed) && suffix.chars().all(allowed) {
            return Some(format!("{prefix}.{suffix}"));
        }
    }
    None
}

fn protocol_qualified_tool_name(text: &str) -> String {
    let trimmed = js_trim(text);
    if let Some(stripped) = trimmed.strip_prefix("mcp__")
        && let Some(qualified) = protocol_qualified_attempt(stripped)
    {
        return qualified;
    }
    protocol_qualified_attempt(trimmed).unwrap_or_else(|| trimmed.to_string())
}

fn bridged_name_from_input(request: &Value) -> Result<Value, String> {
    let has_name = request
        .get("hasName")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let input = request
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let value = if has_name {
        input.get("name")
    } else {
        input.get("tool")
    };
    let value = match value {
        Some(Value::String(text)) => {
            if !text.is_ascii() {
                return Err("invalidRequest".to_string());
            }
            Value::String(text.clone())
        }
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn calls_discovery_tool_from_input(request: &Value) -> Result<Value, String> {
    let has_name = request.get("hasName").and_then(Value::as_bool) == Some(true);
    let named = match request.get("input") {
        Some(Value::Object(input)) => {
            let value = if has_name {
                input.get("name")
            } else {
                input.get("tool")
            };
            match value {
                Some(Value::String(text)) => {
                    if !text.is_ascii() {
                        return Err("invalidRequest".to_string());
                    }
                    Some(text.clone())
                }
                _ => None,
            }
        }
        _ => None,
    };
    let matched = named.as_ref().is_some_and(|name| {
        let qualified = protocol_qualified_tool_name(name);
        qualified
            .strip_prefix("openbot.tool_")
            .is_some_and(|suffix| suffix == "search" || suffix == "describe")
    });
    let mut out = Map::new();
    out.insert("result".to_string(), Value::Bool(matched));
    Ok(Value::Object(out))
}

fn call_arguments_from_input(request: &Value) -> Result<Value, String> {
    let sent = request.get("sent").ok_or_else(|| "invalidRequest".to_string())?;
    let arguments = match sent {
        Value::Null => Value::Object(Map::new()),
        Value::String(text) => {
            let trimmed = text.trim_matches(is_js_whitespace);
            if trimmed.is_empty() || trimmed == "null" {
                Value::Object(Map::new())
            } else {
                decode_arguments_text(text).unwrap_or(Value::Null)
            }
        }
        Value::Object(_) => sent.clone(),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("arguments".to_string(), arguments);
    Ok(Value::Object(out))
}

fn value_is_ascii(value: &Value) -> bool {
    match value {
        Value::String(text) => text.is_ascii(),
        Value::Array(items) => items.iter().all(value_is_ascii),
        Value::Object(map) => map.iter().all(|(key, item)| key.is_ascii() && value_is_ascii(item)),
        _ => true,
    }
}

fn names_in_search_from_params(request: &Value) -> Result<Value, String> {
    let params = request
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let tool = params.get("tool").cloned().unwrap_or(Value::Null);
    let arguments = params.get("arguments").cloned();
    let names = request.get("names").cloned().unwrap_or(Value::Null);
    if !value_is_ascii(&tool)
        || arguments.as_ref().is_some_and(|value| !value_is_ascii(value))
        || !value_is_ascii(&names)
    {
        return Err("invalidRequest".to_string());
    }
    let mut payload = Map::new();
    payload.insert("tool".to_string(), tool);
    if let Some(arguments) = arguments {
        payload.insert("arguments".to_string(), arguments);
    }
    payload.insert("names".to_string(), names);
    names_in_search(&Value::Object(payload))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "toolDefinitions" => td_op_tool_definitions(&request),
        "mcpCatalogTools" => td_op_mcp_catalog_tools(&request),
        "refusedCallText" => td_op_refused_call_text(&request),
        "resolveDeferred" => td_op_resolve_deferred(&request),
        "deferredNullValue" => td_op_deferred_null_value(&request),
        "deferredCall" => td_op_deferred_call(&request),
        "searchTerms" => td_op_search_terms(&request),
        "searchTermsFromParams" => td_op_search_terms_from_params(&request),
        "withoutRepeatedEnvelope" => td_op_without_repeated_envelope(&request),
        "deferredCallArguments" => td_op_deferred_call_arguments(&request),
        "unknownToolNamesText" => td_op_unknown_tool_names_text(&request),
        "browserToolsPrimer" => td2_op_browser_tools_primer(&request),
        "pathWord" => td_op_path_word(&request),
        "decodeArgumentsText" => td_op_decode_arguments_text(&request),
        "discover" => discover(&request),
        "callArguments" => call_arguments(&request),
        "namesInSearch" => names_in_search(&request),
        "isDiscoveryTool" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(is_discovery_tool(name)));
            Ok(Value::Object(out))
        }
        "words" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert(
                "words".to_string(),
                Value::Array(words(text).into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(out))
        }
        "bridgedNameFromInput" => bridged_name_from_input(&request),
        "callsDiscoveryToolFromInput" => calls_discovery_tool_from_input(&request),
        "callArgumentsFromInput" => call_arguments_from_input(&request),
        "namesInSearchFromParams" => names_in_search_from_params(&request),
        "bridgedName" => {
            let present = request
                .get("present")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            if present {
                match request.get("value") {
                    Some(Value::String(text)) => {
                        out.insert("value".to_string(), Value::String(text.clone()));
                    }
                    _ => {
                        out.insert("value".to_string(), Value::Null);
                    }
                }
            } else {
                out.insert("value".to_string(), Value::Null);
            }
            Ok(Value::Object(out))
        }
        "claudeBridgedToolName" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let value = if name != "mcp__openbot__tool_call" {
                name.to_string()
            } else {
                match (
                    request.get("entryNamespace").and_then(Value::as_str),
                    request.get("entryTool").and_then(Value::as_str),
                ) {
                    (Some(namespace), Some(tool)) => format!("mcp__{namespace}__{tool}"),
                    _ => name.to_string(),
                }
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(out))
        }
        "callsDiscoveryTool" => {
            let named = request.get("named").and_then(Value::as_str);
            let qualified = request
                .get("qualified")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let matched = named.is_some()
                && qualified.strip_prefix("openbot.tool_").is_some_and(|suffix| {
                    suffix == "search" || suffix == "describe"
                });
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(matched));
            Ok(Value::Object(out))
        }
        "catalogNames" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut groups: Vec<(String, Vec<String>)> = Vec::new();
            for entry in entries {
                let namespace = entry.get("namespace").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let tool = entry.get("tool").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                match groups.iter_mut().find(|(name, _)| name == namespace) {
                    Some((_, tools)) => tools.push(tool.to_string()),
                    None => groups.push((namespace.to_string(), vec![tool.to_string()])),
                }
            }
            let value = groups
                .iter()
                .map(|(namespace, tools)| format!("{namespace}.{{{}}}", tools.join(", ")))
                .collect::<Vec<_>>()
                .join("; ");
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(out))
        }
        "compactPlan" => {
            let namespaces = request
                .get("namespaces")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let openbot_name = request.get("openbotName").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let compact_names = request
                .get("compactNames")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let compact: Vec<String> = compact_names
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(|| "invalidRequest".to_string()))
                .collect::<Result<Vec<_>, String>>()?;
            let mut plan: Vec<Value> = Vec::new();
            for namespace in namespaces {
                let name = namespace.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let tools = namespace.get("tools").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
                if name != openbot_name {
                    plan.push(Value::Null);
                    continue;
                }
                let mut row: Vec<Value> = Vec::new();
                for tool in tools {
                    let tool_name = tool.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                    let found = compact.iter().position(|candidate| candidate == tool_name);
                    row.push(found.map_or(Value::Null, |index| Value::from(index as u64)));
                }
                plan.push(Value::Array(row));
            }
            let mut out = Map::new();
            out.insert("plan".to_string(), Value::Array(plan));
            Ok(Value::Object(out))
        }
        "catalogToolsPlan" => {
            let namespaces = request
                .get("namespaces")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let catalog = request
                .get("catalog")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let openbot_name = request.get("openbotName").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let own_search = request
                .get("ownSearch")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let own: Vec<String> = own_search
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(|| "invalidRequest".to_string()))
                .collect::<Result<Vec<_>, String>>()?;
            let mut listed_plan: Vec<Value> = Vec::new();
            let mut added_plan: Vec<Value> = Vec::new();
            for namespace in namespaces {
                let name = namespace.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let tools = namespace.get("tools").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
                let mut kept: Vec<Value> = Vec::new();
                let mut kept_names: Vec<String> = Vec::new();
                for (index, tool) in tools.iter().enumerate() {
                    let tool_name = tool.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                    if name == openbot_name && own.contains(&tool_name.to_string()) {
                        continue;
                    }
                    kept.push(Value::from(index as u64));
                    kept_names.push(tool_name.to_string());
                }
                listed_plan.push(Value::Array(kept));
                let mut added: Vec<Value> = Vec::new();
                for (index, entry) in catalog.iter().enumerate() {
                    let entry_namespace = entry.get("namespace").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    let entry_tool = entry.get("tool").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    if entry_namespace == name && !kept_names.iter().any(|candidate| candidate == entry_tool) {
                        added.push(Value::from(index as u64));
                    }
                }
                added_plan.push(Value::Array(added));
            }
            let mut out = Map::new();
            out.insert("listed".to_string(), Value::Array(listed_plan));
            out.insert("added".to_string(), Value::Array(added_plan));
            Ok(Value::Object(out))
        }
        "channelToolsPlan" => {
            let namespaces = request
                .get("namespaces")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let channel = request
                .get("channel")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let openbot_name = request.get("openbotName").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let mut plan: Vec<Value> = Vec::new();
            for namespace in namespaces {
                let name = namespace.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                if name != openbot_name {
                    plan.push(Value::Null);
                    continue;
                }
                let tools = namespace.get("tools").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
                let names: Vec<String> = tools
                    .iter()
                    .map(|item| item.as_str().map(str::to_string).ok_or_else(|| "invalidRequest".to_string()))
                    .collect::<Result<Vec<_>, String>>()?;
                let mut row: Vec<Value> = Vec::new();
                for (index, qualified) in channel.iter().enumerate() {
                    let qualified_name = qualified.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                    let tool_name = qualified_name.rsplit('.').next().unwrap_or(qualified_name);
                    if !names.iter().any(|candidate| candidate == tool_name) {
                        row.push(Value::from(index as u64));
                    }
                }
                plan.push(Value::Array(row));
            }
            let mut out = Map::new();
            out.insert("plan".to_string(), Value::Array(plan));
            Ok(Value::Object(out))
        }
        "givesBrowserSchemas" => {
            let tools = request
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let prefix = request.get("prefix").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let matched = tools.iter().any(|tool| {
                tool.get("hasSchema").and_then(Value::as_bool) == Some(true)
                    && tool.get("name").and_then(Value::as_str).is_some_and(|name| name.starts_with(prefix))
            });
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(matched));
            Ok(Value::Object(out))
        }
        "repairJsonText" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let units: Vec<u16> = text.encode_utf16().collect();
            let repaired_units = repair_json_text(&units);
            let repaired: String = std::char::decode_utf16(repaired_units.iter().copied())
                .collect::<Result<String, _>>()
                .map_err(|_| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(repaired));
            Ok(Value::Object(out))
        }
        "trailingClosers" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut candidates = Vec::new();
            for units in trimmed_closer_candidates(text) {
                let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
                candidates.push(Value::String(decoded.map_err(|_| "invalidRequest".to_string())?));
            }
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Array(candidates));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}


#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_discovery_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tool_discovery_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
