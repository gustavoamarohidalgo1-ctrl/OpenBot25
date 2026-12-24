use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const READY_SEARCH_RESULTS: usize = 3;

#[derive(Clone)]
struct Entry {
    name: String,
    namespace: String,
    tool: String,
    description: String,
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn text_or_empty(value: &Value, key: &str) -> String {
    field_str(value, key).unwrap_or("").to_string()
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_entries(request: &Value) -> Result<Vec<Entry>, String> {
    let values = request
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| {
            Ok(Entry {
                name: field_str(value, "name").ok_or_else(invalid)?.to_string(),
                namespace: field_str(value, "namespace")
                    .ok_or_else(invalid)?
                    .to_string(),
                tool: field_str(value, "tool").ok_or_else(invalid)?.to_string(),
                description: field_str(value, "description")
                    .ok_or_else(invalid)?
                    .to_string(),
            })
        })
        .collect()
}

fn discover(request: &Value) -> Result<Value, String> {
    let entries = parse_entries(request)?;
    let queries: Vec<String> = request
        .get("queries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect::<Result<_, _>>()?;
    let terms: Vec<String> = request
        .get("terms")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect::<Result<_, _>>()?;
    let term_set: BTreeSet<&str> = terms.iter().map(String::as_str).collect();
    let limit = request
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(5)
        .max(0) as usize;
    let openbot_namespace = field_str(request, "openbotNamespace").unwrap_or("");
    let browser_namespace = field_str(request, "browserNamespace").unwrap_or("");
    let browser_script_name = field_str(request, "browserScriptName").unwrap_or("");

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
        let exact = queries
            .iter()
            .any(|query| query == &entry.name || query == &entry.tool);
        let strong = exact
            || words(&entry.tool)
                .iter()
                .all(|word| term_set.contains(word.as_str()));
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
            matches.push(Scored {
                index,
                exact,
                strong,
                score,
            });
        }
    }
    matches.sort_by(|left, right| {
        right
            .exact
            .cmp(&left.exact)
            .then_with(|| right.score.cmp(&left.score))
            .then_with(|| left.index.cmp(&right.index))
    });
    let mut found: Vec<(usize, bool)> = matches
        .iter()
        .take(limit)
        .map(|scored| (scored.index, scored.strong))
        .collect();
    let mut ready: Vec<usize> = found
        .iter()
        .filter(|(_, strong)| *strong)
        .take(READY_SEARCH_RESULTS)
        .map(|(index, _)| *index)
        .collect();

    let workflow_search = terms
        .iter()
        .any(|term| term == "workflow" || term == "workflows");
    let canvas_search = terms
        .iter()
        .any(|term| term == "canvas" || term == "canvases");
    if workflow_search {
        ready.retain(|index| {
            matches
                .iter()
                .any(|scored| scored.index == *index && scored.exact)
        });
    }
    if workflow_search || canvas_search {
        for (index, entry) in entries.iter().enumerate() {
            let is_workflow = entry.namespace == openbot_namespace
                && words(&entry.tool)
                    .iter()
                    .any(|word| word == "workflow" || word == "workflows");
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
    if ready
        .iter()
        .any(|index| entries[*index].namespace == browser_namespace)
    {
        let script_index = entries
            .iter()
            .position(|entry| entry.name == browser_script_name)
            .ok_or_else(invalid)?;
        if !found
            .iter()
            .any(|(found_index, _)| *found_index == script_index)
        {
            found.push((script_index, true));
        }
        if !ready.contains(&script_index) {
            ready.push(script_index);
        }
    }

    let found_values: Vec<Value> = found
        .into_iter()
        .map(|(index, strong)| json!({ "index": index, "strong": strong }))
        .collect();
    Ok(json!({
        "found": found_values,
        "ready": ready
    }))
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
        && slice
            .iter()
            .all(|unit| char::from_u32(u32::from(*unit)).is_some_and(|ch| ch.is_ascii_hexdigit()))
}

fn path_word_u16(units: &[u16], start: usize) -> (usize, bool) {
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
            let (end, path) = path_word_u16(units, index);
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
        .ok_or_else(invalid)?;
    if !present {
        return Ok(Value::Object(Map::new()));
    }
    let sent = request.get("sent").ok_or_else(invalid)?;
    match sent {
        Value::Null => Ok(Value::Object(Map::new())),
        Value::String(text) => {
            let trimmed = js_trim(text);
            if trimmed.is_empty() || trimmed == "null" {
                Ok(Value::Object(Map::new()))
            } else {
                Ok(decode_arguments_text(text).unwrap_or(Value::Null))
            }
        }
        Value::Object(_) => Ok(sent.clone()),
        _ => Ok(Value::Null),
    }
}

fn protocol_qualified_attempt(text: &str) -> Option<String> {
    let allowed = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
    for (index, _) in text.match_indices("__") {
        let prefix = &text[..index];
        let suffix = &text[index + 2..];
        if !prefix.is_empty()
            && !suffix.is_empty()
            && prefix.chars().all(allowed)
            && suffix.chars().all(allowed)
        {
            return Some(format!("{prefix}.{suffix}"));
        }
    }
    None
}

fn qualified_tool_name(text: &str) -> String {
    let trimmed = js_trim(text);
    if let Some(stripped) = trimmed.strip_prefix("mcp__")
        && let Some(qualified) = protocol_qualified_attempt(stripped)
    {
        return qualified;
    }
    protocol_qualified_attempt(trimmed).unwrap_or_else(|| trimmed.to_string())
}

fn is_discovery_tool(name: &str) -> bool {
    let qualified = qualified_tool_name(name);
    matches!(
        qualified.strip_prefix("openbot.tool_"),
        Some("search" | "describe" | "call")
    )
}

fn names_in_search(request: &Value) -> Result<Value, String> {
    let tool = field_str(request, "tool").ok_or_else(invalid)?;
    let names = request
        .get("names")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if tool != "tool_search" {
        return Ok(Value::Array(Vec::new()));
    }
    let Some(arguments) = request.get("arguments").and_then(Value::as_object) else {
        return Ok(Value::Array(Vec::new()));
    };
    for key in arguments.keys() {
        if key != "queries" && key != "query" && key != "limit" {
            return Ok(Value::Array(Vec::new()));
        }
    }
    let mut queries: Vec<String> = Vec::new();
    if let Some(raw_queries) = arguments.get("queries") {
        let Some(items) = raw_queries.as_array() else {
            return Ok(Value::Array(Vec::new()));
        };
        if items.is_empty() || items.len() > 10 {
            return Ok(Value::Array(Vec::new()));
        }
        for item in items {
            let Some(text) = item.as_str() else {
                return Ok(Value::Array(Vec::new()));
            };
            let trimmed = js_trim(text);
            if trimmed.is_empty() || utf16_len(trimmed) > 200 {
                return Ok(Value::Array(Vec::new()));
            }
            queries.push(trimmed.to_lowercase());
        }
    }
    if let Some(raw_query) = arguments.get("query") {
        let Some(text) = raw_query.as_str() else {
            return Ok(Value::Array(Vec::new()));
        };
        let trimmed = js_trim(text);
        if trimmed.is_empty() || utf16_len(trimmed) > 200 {
            return Ok(Value::Array(Vec::new()));
        }
        queries.push(trimmed.to_lowercase());
    }
    if queries.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    if let Some(raw_limit) = arguments.get("limit") {
        let valid_limit = raw_limit
            .as_f64()
            .is_some_and(|number| number.fract() == 0.0 && (1.0..=10.0).contains(&number));
        if !valid_limit {
            return Ok(Value::Array(Vec::new()));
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
    Ok(Value::Array(filtered))
}

fn bridged_name_from_input(request: &Value) -> Result<Value, String> {
    let Some(input) = request.get("input").and_then(Value::as_object) else {
        return Ok(Value::Null);
    };
    let field = if input.contains_key("name") {
        input.get("name")
    } else if input.contains_key("tool") {
        input.get("tool")
    } else {
        None
    };
    match field {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Ok(Value::Null),
    }
}

fn calls_discovery_tool_from_input(request: &Value) -> Result<Value, String> {
    let named = request
        .get("input")
        .and_then(Value::as_object)
        .and_then(|input| {
            let field = if input.contains_key("name") {
                input.get("name")
            } else {
                input.get("tool")
            };
            field.and_then(Value::as_str)
        });
    let matched = named.is_some_and(|name| {
        let qualified = qualified_tool_name(name);
        matches!(
            qualified.strip_prefix("openbot.tool_"),
            Some("search" | "describe")
        )
    });
    Ok(Value::Bool(matched))
}

fn refused_call_text(request: &Value) -> Value {
    if !flag(request, "success") {
        if flag(request, "hasUnrecognizedKeys") {
            return Value::String(text_or_empty(request, "envelopeKeysText"));
        }
        if flag(request, "hasCustom") {
            return Value::String(text_or_empty(request, "missingNameText"));
        }
        if flag(request, "hasArgumentsIssue") {
            return Value::String(text_or_empty(request, "argumentsText"));
        }
        return Value::Null;
    }
    let match_count = request
        .get("matchCount")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let has_match = request.get("matchName").is_some_and(Value::is_string);
    if has_match && match_count == 1 {
        Value::String(text_or_empty(request, "suggestText"))
    } else {
        Value::String(text_or_empty(request, "unknownText"))
    }
}

fn search_terms_from_params(request: &Value) -> Result<Value, String> {
    if !flag(request, "success") {
        return Ok(Value::Null);
    }
    let queries_raw = request
        .get("queries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut queries: Vec<String> = Vec::new();
    for item in queries_raw {
        queries.push(item.as_str().ok_or_else(invalid)?.to_lowercase());
    }
    match request.get("query") {
        Some(Value::String(text)) => queries.push(text.to_lowercase()),
        Some(Value::Null) | None => {}
        Some(_) => return Err(invalid()),
    }
    let mut terms: Vec<String> = Vec::new();
    for query in &queries {
        for word in words(query) {
            if !terms.contains(&word) {
                terms.push(word);
            }
        }
    }
    Ok(json!({
        "queries": queries,
        "terms": terms,
        "limit": request.get("limit").cloned().unwrap_or(Value::Null)
    }))
}

fn without_repeated_envelope(request: &Value) -> Value {
    if flag(request, "sentNull") {
        return Value::Null;
    }
    let keys_len = request.get("keysLen").and_then(Value::as_i64).unwrap_or(0);
    let repeated = request.get("outerName").is_some_and(Value::is_string)
        && request.get("innerName").is_some_and(Value::is_string)
        && request.get("qualifiedInner") == request.get("qualifiedOuter");
    if repeated && keys_len == 2 && flag(request, "hasArguments") {
        request.get("sentArguments").cloned().unwrap_or(Value::Null)
    } else {
        request.get("sent").cloned().unwrap_or(Value::Null)
    }
}

fn mcp_catalog_tools(request: &Value) -> Value {
    let entries = request
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut pairs: Vec<Value> = Vec::with_capacity(entries.len());
    for entry in &entries {
        let mut schema = entry
            .get("inputSchema")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        schema.insert("type".to_string(), Value::String("object".to_string()));
        let guidance = text_or_empty(entry, "guidance");
        if !guidance.is_empty() {
            schema.insert("description".to_string(), Value::String(guidance));
        }
        pairs.push(json!([
            text_or_empty(entry, "name"),
            {
                "type": "function",
                "name": text_or_empty(entry, "tool"),
                "description": text_or_empty(entry, "description"),
                "inputSchema": Value::Object(schema)
            }
        ]));
    }
    Value::Array(pairs)
}

fn compact_plan(request: &Value) -> Result<Value, String> {
    let namespaces = request
        .get("namespaces")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let openbot_name = field_str(request, "openbotName").ok_or_else(invalid)?;
    let compact: Vec<String> = request
        .get("compactNames")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect::<Result<_, _>>()?;
    let mut plan: Vec<Value> = Vec::new();
    for namespace in namespaces {
        let name = field_str(namespace, "name").ok_or_else(invalid)?;
        let tools = namespace
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        if name != openbot_name {
            plan.push(Value::Null);
            continue;
        }
        let mut row: Vec<Value> = Vec::new();
        for tool in tools {
            let tool_name = tool.as_str().ok_or_else(invalid)?;
            let found = compact.iter().position(|candidate| candidate == tool_name);
            row.push(found.map_or(Value::Null, |index| Value::from(index as u64)));
        }
        plan.push(Value::Array(row));
    }
    Ok(Value::Array(plan))
}

fn catalog_tools_plan(request: &Value) -> Result<Value, String> {
    let namespaces = request
        .get("namespaces")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let catalog = request
        .get("catalog")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let openbot_name = field_str(request, "openbotName").ok_or_else(invalid)?;
    let own: Vec<String> = request
        .get("ownSearch")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect::<Result<_, _>>()?;
    let mut listed_plan: Vec<Value> = Vec::new();
    let mut added_plan: Vec<Value> = Vec::new();
    for namespace in namespaces {
        let name = field_str(namespace, "name").ok_or_else(invalid)?;
        let tools = namespace
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        let mut kept: Vec<Value> = Vec::new();
        let mut kept_names: Vec<String> = Vec::new();
        for (index, tool) in tools.iter().enumerate() {
            let tool_name = tool.as_str().ok_or_else(invalid)?;
            if name == openbot_name && own.iter().any(|candidate| candidate == tool_name) {
                continue;
            }
            kept.push(Value::from(index as u64));
            kept_names.push(tool_name.to_string());
        }
        listed_plan.push(Value::Array(kept));
        let mut added: Vec<Value> = Vec::new();
        for (index, entry) in catalog.iter().enumerate() {
            let entry_namespace = field_str(entry, "namespace").ok_or_else(invalid)?;
            let entry_tool = field_str(entry, "tool").ok_or_else(invalid)?;
            if entry_namespace == name && !kept_names.iter().any(|candidate| candidate == entry_tool) {
                added.push(Value::from(index as u64));
            }
        }
        added_plan.push(Value::Array(added));
    }
    Ok(json!({ "listed": listed_plan, "added": added_plan }))
}

fn channel_tools_plan(request: &Value) -> Result<Value, String> {
    let namespaces = request
        .get("namespaces")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let channel = request
        .get("channel")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let openbot_name = field_str(request, "openbotName").ok_or_else(invalid)?;
    let mut plan: Vec<Value> = Vec::new();
    for namespace in namespaces {
        let name = field_str(namespace, "name").ok_or_else(invalid)?;
        if name != openbot_name {
            plan.push(Value::Null);
            continue;
        }
        let tools = namespace
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        let names: Vec<String> = tools
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
            .collect::<Result<_, _>>()?;
        let mut row: Vec<Value> = Vec::new();
        for (index, qualified) in channel.iter().enumerate() {
            let qualified_name = qualified.as_str().ok_or_else(invalid)?;
            let tool_name = qualified_name.rsplit('.').next().unwrap_or(qualified_name);
            if !names.iter().any(|candidate| candidate == tool_name) {
                row.push(Value::from(index as u64));
            }
        }
        plan.push(Value::Array(row));
    }
    Ok(Value::Array(plan))
}

fn path_word_chars(text: &str, start: i64) -> (i64, bool) {
    let chars: Vec<char> = text.chars().collect();
    let json_escapes = |ch: char| matches!(ch, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't');
    let starts_unicode = |index: usize| -> bool {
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
            if next == '\\' || (!json_escapes(next) && !starts_unicode(index)) {
                path = true;
            }
            index += 1;
        }
        index += 1;
    }
    (index as i64, path)
}

fn decode_arguments_op(request: &Value) -> Value {
    let text = text_or_empty(request, "text");
    let repaired = text_or_empty(request, "repaired");
    let collect_strings = |key: &str| -> Vec<String> {
        request
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut candidates: Vec<String> = vec![text, repaired];
    candidates.extend(collect_strings("trimmed"));
    candidates.extend(collect_strings("trimmedRepaired"));
    for candidate in &candidates {
        if let Ok(value) = serde_json::from_str::<Value>(candidate) {
            if value.is_object() {
                return value;
            }
            return Value::Null;
        }
    }
    Value::Null
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = field_str(&request, "op").ok_or_else(invalid)?;
    let value = match op {
        "toolDiscoveryState.discover" => discover(&request)?,
        "toolDiscoveryState.callArguments" => call_arguments(&request)?,
        "toolDiscoveryState.namesInSearch" => names_in_search(&request)?,
        "toolDiscoveryState.words" => Value::Array(
            words(field_str(&request, "text").ok_or_else(invalid)?)
                .into_iter()
                .map(Value::String)
                .collect(),
        ),
        "toolDiscoveryState.isDiscoveryTool" => {
            Value::Bool(is_discovery_tool(field_str(&request, "name").ok_or_else(invalid)?))
        }
        "toolDiscoveryState.isDiscoveryQualified" => {
            let qualified = field_str(&request, "qualified").ok_or_else(invalid)?;
            Value::Bool(matches!(
                qualified.strip_prefix("openbot.tool_"),
                Some("search" | "describe" | "call")
            ))
        }
        "toolDiscoveryState.mayNameMcpTool" => {
            let names = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            Value::Bool(names.iter().any(|entry| {
                entry
                    .as_str()
                    .is_some_and(|name| !is_discovery_tool(name))
            }))
        }
        "toolDiscoveryState.visibleToolChoice" => {
            let own_search = flag(&request, "ownSearch");
            Value::String(if own_search { "own" } else { "all" }.to_string())
        }
        "toolDiscoveryState.visibleDynamicChoice" => {
            let provider = field_str(&request, "provider").ok_or_else(invalid)?;
            let own_search = flag(&request, "ownSearch");
            let choice = match provider {
                "kimi" => "kimi",
                "antigravity" => "antigravity",
                _ if own_search => "own",
                _ => "all",
            };
            Value::String(choice.to_string())
        }
        "toolDiscoveryState.catalogNamesJoin" => {
            let names: Vec<&str> = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?
                .iter()
                .map(|entry| entry.as_str().ok_or_else(invalid))
                .collect::<Result<_, _>>()?;
            Value::String(names.join(", "))
        }
        "toolDiscoveryState.bridgedName" => bridged_name_from_input(&request)?,
        "toolDiscoveryState.callsDiscoveryTool" => calls_discovery_tool_from_input(&request)?,
        "toolDiscoveryState.claudeBridgedToolName" => {
            let name = field_str(&request, "name").ok_or_else(invalid)?;
            let resolved = if name != "mcp__openbot__tool_call" {
                name.to_string()
            } else {
                match (
                    field_str(&request, "entryNamespace"),
                    field_str(&request, "entryTool"),
                ) {
                    (Some(namespace), Some(tool)) => format!("mcp__{namespace}__{tool}"),
                    _ => name.to_string(),
                }
            };
            Value::String(resolved)
        }
        "toolDiscoveryState.compactPlan" => compact_plan(&request)?,
        "toolDiscoveryState.catalogToolsPlan" => catalog_tools_plan(&request)?,
        "toolDiscoveryState.channelToolsPlan" => channel_tools_plan(&request)?,
        "toolDiscoveryState.mcpCatalogTools" => mcp_catalog_tools(&request),
        "toolDiscoveryState.browserToolsPrimer" => json!({
            "call": request.get("callNote").cloned().unwrap_or(Value::Null),
            "tools": request.get("tools").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
            "guidance": request.get("guidance").cloned().unwrap_or_else(|| Value::Array(Vec::new()))
        }),
        "toolDiscoveryState.givesBrowserSchemas" => {
            let tools = request
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let prefix = field_str(&request, "prefix").ok_or_else(invalid)?;
            Value::Bool(tools.iter().any(|tool| {
                flag(tool, "hasSchema")
                    && field_str(tool, "name").is_some_and(|name| name.starts_with(prefix))
            }))
        }
        "toolDiscoveryState.withoutRepeatedEnvelope" => without_repeated_envelope(&request),
        "toolDiscoveryState.deferredCallArguments" => {
            if flag(&request, "isDiscovery") {
                Value::String(text_or_empty(&request, "discoveryText"))
            } else if let Some(error) = field_str(&request, "errorText") {
                if flag(&request, "namedInCatalog") {
                    Value::String(error.to_string())
                } else if let Some(note) = field_str(&request, "noteText").filter(|n| !n.is_empty()) {
                    Value::String(format!("{error} {note}"))
                } else {
                    Value::String(error.to_string())
                }
            } else {
                Value::Null
            }
        }
        "toolDiscoveryState.refusedCallText" => refused_call_text(&request),
        "toolDiscoveryState.resolveDeferred" => {
            if !flag(&request, "ok") {
                Value::Null
            } else {
                let mut params = request
                    .get("params")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                params.insert("namespace".to_string(), Value::String(text_or_empty(&request, "namespace")));
                params.insert("tool".to_string(), Value::String(text_or_empty(&request, "tool")));
                params.insert("arguments".to_string(), request.get("args").cloned().unwrap_or(Value::Null));
                Value::Object(params)
            }
        }
        "toolDiscoveryState.deferredNullValue" => {
            if !flag(&request, "entryFound") || !flag(&request, "argsIsRecord") {
                Value::Null
            } else if let Some(paths) = field_str(&request, "pathsText").filter(|p| !p.is_empty()) {
                let _ = paths;
                Value::String(text_or_empty(&request, "errorText"))
            } else {
                Value::Null
            }
        }
        "toolDiscoveryState.deferredCall" => {
            if !flag(&request, "ok") {
                Value::Null
            } else {
                json!({
                    "name": text_or_empty(&request, "name"),
                    "arguments": request.get("arguments").cloned().unwrap_or(Value::Null)
                })
            }
        }
        "toolDiscoveryState.searchTermsFromParams" => search_terms_from_params(&request)?,
        "toolDiscoveryState.unknownToolNamesText" => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(text) = field_str(&request, "otherText").filter(|t| !t.is_empty()) {
                parts.push(text.to_string());
            }
            if let Some(text) = field_str(&request, "discoveryText").filter(|t| !t.is_empty()) {
                parts.push(text.to_string());
            }
            Value::String(parts.join(" "))
        }
        "toolDiscoveryState.pathWord" => {
            let (end, path) = path_word_chars(
                field_str(&request, "text").unwrap_or(""),
                request.get("start").and_then(Value::as_i64).unwrap_or(0),
            );
            json!({ "end": end, "path": path })
        }
        "toolDiscoveryState.decodeArgumentsText" => decode_arguments_op(&request),
        "toolDiscoveryState.repairJsonText" => {
            let units: Vec<u16> = field_str(&request, "text")
                .ok_or_else(invalid)?
                .encode_utf16()
                .collect();
            let repaired_units = repair_json_text(&units);
            let repaired: String = std::char::decode_utf16(repaired_units)
                .collect::<Result<String, _>>()
                .map_err(|_| invalid())?;
            Value::String(repaired)
        }
        "toolDiscoveryState.trailingClosers" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let mut candidates = Vec::new();
            for units in trimmed_closer_candidates(text) {
                let decoded: String = std::char::decode_utf16(units)
                    .collect::<Result<String, _>>()
                    .map_err(|_| invalid())?;
                candidates.push(Value::String(decoded));
            }
            Value::Array(candidates)
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
