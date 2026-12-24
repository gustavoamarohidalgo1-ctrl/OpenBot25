use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn change(memory_id: &str, action: &str, text: &str, previous_text: Option<&str>) -> Value {
    let mut out = Map::new();
    out.insert("memoryId".to_string(), Value::String(memory_id.to_string()));
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("text".to_string(), Value::String(text.to_string()));
    if let Some(previous) = previous_text {
        out.insert("previousText".to_string(), Value::String(previous.to_string()));
    }
    Value::Object(out)
}

fn changes_result(changes: Vec<Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("changes".to_string(), Value::Array(changes));
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct MemoryEntryLite {
    key: String,
    id: String,
    text: String,
    origin: String,
    site: Option<String>,
}

fn entry_value(entry: &MemoryEntryLite) -> Value {
    let mut out = Map::new();
    out.insert("key".to_string(), Value::String(entry.key.clone()));
    out.insert("id".to_string(), Value::String(entry.id.clone()));
    out.insert("text".to_string(), Value::String(entry.text.clone()));
    out.insert("origin".to_string(), Value::String(entry.origin.clone()));
    if let Some(site) = &entry.site {
        out.insert("site".to_string(), Value::String(site.clone()));
    }
    Value::Object(out)
}

fn parse_entries(value: &Value) -> Result<Vec<MemoryEntryLite>, String> {
    let items = value.as_array().ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        let id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
        let key = item.get("key").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| id.clone());
        out.push(MemoryEntryLite {
            key,
            id,
            text: item.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
            origin: item.get("origin").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
            site: item.get("site").and_then(Value::as_str).map(str::to_owned),
        });
    }
    Ok(out)
}

fn map_set(entries: &mut Vec<MemoryEntryLite>, entry: MemoryEntryLite) {
    match entries.iter().position(|existing| existing.key == entry.key) {
        Some(position) => entries[position] = entry,
        None => entries.push(entry),
    }
}

fn map_delete(entries: &mut Vec<MemoryEntryLite>, key: &str) {
    entries.retain(|existing| existing.key != key);
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0 && !value.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for ch in text.chars() {
        if is_js_whitespace(ch) {
            if !in_run {
                out.push(' ');
                in_run = true;
            }
        } else {
            out.push(ch);
            in_run = false;
        }
    }
    out
}

fn normalize_text(value: &str) -> String {
    collapse_whitespace(value).trim().to_lowercase()
}

fn normalize_site(hostname: &str, max_length: usize) -> Option<String> {
    let lowered = hostname.to_ascii_lowercase();
    let without_dot = lowered.strip_suffix('.').unwrap_or(&lowered);
    let site = without_dot.strip_prefix("www.").unwrap_or(without_dot);
    if site.is_empty() || site.chars().count() > max_length {
        None
    } else {
        Some(site.to_string())
    }
}

fn extract_hostname(trimmed: &str) -> Option<String> {
    let bytes = trimmed.as_bytes();
    let mut has_scheme = false;
    if bytes.first().is_some_and(|byte| byte.is_ascii_alphabetic()) {
        let mut index = 1;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b':' {
                has_scheme = bytes.get(index + 1) == Some(&b'/') && bytes.get(index + 2) == Some(&b'/');
                break;
            }
            if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
                break;
            }
            index += 1;
        }
    }
    let url = if has_scheme { trimmed.to_string() } else { format!("https://{trimmed}") };
    let after = url.split("://").nth(1)?;
    let authority = after.split(['/', '\\', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map(|(_, host)| host).unwrap_or(authority);
    let host = if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        &hostport[..=end]
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty()
        || host.bytes().any(|byte| {
            byte <= b' '
                || matches!(byte, b'#' | b'<' | b'>' | b'?' | b'@' | b'[' | b']' | b'\\' | b'^' | b'|')
                    && !host.starts_with('[')
        })
    {
        return None;
    }
    Some(host.to_string())
}

fn review_site_value(raw: Option<&Value>) -> Value {
    let normalized = raw
        .and_then(Value::as_str)
        .filter(|site| !site.is_empty())
        .and_then(|site| {
            let trimmed = site.trim_matches(is_js_space);
            let trimmed_len = trimmed.encode_utf16().count();
            if trimmed_len == 0 || trimmed_len > 2048 {
                return None;
            }
            extract_hostname(trimmed).and_then(|host| normalize_site(&host, 253))
        });
    let mut out = Map::new();
    if let Some(site) = normalized {
        out.insert("site".to_string(), Value::String(site));
    }
    Value::Object(out)
}

fn merge_site(arguments: &mut Map<String, Value>, operation: &Map<String, Value>) {
    if let Some(Value::Object(site)) = operation.get("site") {
        for (key, value) in site {
            arguments.insert(key.clone(), value.clone());
        }
    }
}

fn essential_bytes_of_memories(memories: &[Value]) -> Result<u64, String> {
    let mut entries: Vec<Value> = Vec::new();
    for memory in memories {
        let Some(record) = memory.as_object() else {
            return Err(invalid());
        };
        let mut entry = Map::new();
        for key in ["id", "text", "origin"] {
            if let Some(value) = record.get(key) {
                entry.insert(key.to_string(), value.clone());
            }
        }
        if let Some(site) = record.get("site")
            && js_truthy(site)
        {
            entry.insert("site".to_string(), site.clone());
        }
        entries.push(Value::Object(entry));
    }
    let body = serde_json::to_string(&Value::Array(entries)).map_err(|_| invalid())?;
    let serialized = format!("<agent_memories count=\"{}\">\n{body}\n</agent_memories>", memories.len());
    Ok(serialized.len() as u64)
}

fn review_base_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let memories = record.get("memories").and_then(Value::as_array).ok_or_else(invalid)?;
    let selections = record.get("selections").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut selection_map: Vec<(String, Value)> = Vec::new();
    for selection in selections {
        let item = selection.as_object().ok_or_else(invalid)?;
        let memory_id = item.get("memoryId").and_then(Value::as_str).ok_or_else(invalid)?;
        let value = Value::Object(item.clone());
        if let Some(existing) = selection_map.iter_mut().find(|(key, _)| key == memory_id) {
            existing.1 = value;
        } else {
            selection_map.push((memory_id.to_string(), value));
        }
    }
    let mut out_memories: Vec<Value> = Vec::new();
    let mut essential: Vec<Value> = Vec::new();
    for memory in memories {
        let item = memory.as_object().ok_or_else(invalid)?;
        let memory_id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        let selection = selection_map.iter().find(|(key, _)| key == memory_id).map(|(_, value)| value);
        let inclusion = selection
            .and_then(|value| value.get("inclusion"))
            .and_then(Value::as_str)
            .unwrap_or("searchable");
        let user_controlled = selection
            .and_then(|value| value.get("userControlled"))
            .and_then(Value::as_bool)
            == Some(true);
        let mut entry = Map::new();
        entry.insert("memory".to_string(), memory.clone());
        entry.insert("inclusion".to_string(), Value::String(inclusion.to_string()));
        entry.insert("userControlled".to_string(), Value::Bool(user_controlled));
        out_memories.push(Value::Object(entry));
        if inclusion == "essential" {
            essential.push(memory.clone());
        }
    }
    let essential_bytes = essential_bytes_of_memories(&essential)?;
    let mut result = Map::new();
    result.insert("epoch".to_string(), record.get("epoch").cloned().unwrap_or(Value::Null));
    result.insert("limit".to_string(), record.get("limit").cloned().unwrap_or(Value::Null));
    result.insert("essentialBytes".to_string(), Value::from(essential_bytes));
    result.insert("memories".to_string(), Value::Array(out_memories));
    Ok(Value::Object(result))
}

fn projected_memories_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = record.get("agentId").and_then(Value::as_str).ok_or_else(invalid)?;
    let turn_id = record.get("turnId").and_then(Value::as_str).ok_or_else(invalid)?;
    let except_call_id = record.get("exceptCallId").and_then(Value::as_str).ok_or_else(invalid)?;
    let epoch = record.get("epoch").ok_or_else(invalid)?;
    let memories = record.get("memories").and_then(Value::as_array).ok_or_else(invalid)?;
    let pending_turns = record.get("pendingTurns").and_then(Value::as_array).ok_or_else(invalid)?;
    let matches = |mutation: &Value| {
        mutation.get("agentId").and_then(Value::as_str) == Some(agent_id)
            && mutation.get("epoch") == Some(epoch)
            && mutation.get("callId").and_then(Value::as_str) != Some(except_call_id)
    };
    let mut others: Vec<&Value> = Vec::new();
    let mut turn_mutations: Vec<&Value> = Vec::new();
    for pair in pending_turns {
        let entry = pair.as_array().ok_or_else(invalid)?;
        if entry.len() != 2 {
            return Err(invalid());
        }
        let pending_turn = entry[0].as_str().ok_or_else(invalid)?;
        let mutations = entry[1].as_array().ok_or_else(invalid)?;
        for mutation in mutations {
            if !matches(mutation) {
                continue;
            }
            if pending_turn == turn_id {
                turn_mutations.push(mutation);
            } else {
                others.push(mutation);
            }
        }
    }
    let mut changed_elsewhere: Vec<String> = Vec::new();
    for mutation in &others {
        if let Some(memory_id) = mutation.get("memoryId")
            && js_truthy(memory_id)
            && let Some(text) = memory_id.as_str()
            && !changed_elsewhere.iter().any(|seen| seen == text)
        {
            changed_elsewhere.push(text.to_string());
        }
    }
    let mut reserved: Vec<String> = Vec::new();
    for mutation in &others {
        if mutation.get("type").and_then(Value::as_str) == Some("remember")
            && !mutation.get("memoryId").is_some_and(js_truthy)
        {
            reserved.push(mutation.get("callId").and_then(Value::as_str).ok_or_else(invalid)?.to_string());
        }
    }
    let mut initial: Vec<Value> = Vec::new();
    for memory in memories {
        let item = memory.as_object().ok_or_else(invalid)?;
        let id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        let text = normalize_text(item.get("text").and_then(Value::as_str).ok_or_else(invalid)?);
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.to_string()));
        entry.insert("text".to_string(), Value::String(text));
        entry.insert(
            "updatedAt".to_string(),
            item.get("updatedAt").cloned().unwrap_or(Value::Null),
        );
        initial.push(Value::Object(entry));
    }
    let mut prepared: Vec<Value> = Vec::new();
    for mutation in &turn_mutations {
        let kind = mutation.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
        let mut out = Map::new();
        out.insert("type".to_string(), Value::String(kind.to_string()));
        if kind == "selection" {
            prepared.push(Value::Object(out));
            continue;
        }
        if kind == "forget" {
            out.insert(
                "memoryId".to_string(),
                mutation.get("memoryId").cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "expectedUpdatedAt".to_string(),
                mutation.get("expectedUpdatedAt").cloned().unwrap_or(Value::Null),
            );
            prepared.push(Value::Object(out));
            continue;
        }
        out.insert(
            "callId".to_string(),
            mutation.get("callId").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "text".to_string(),
            Value::String(normalize_text(
                mutation.get("text").and_then(Value::as_str).ok_or_else(invalid)?,
            )),
        );
        out.insert(
            "memoryId".to_string(),
            match mutation.get("memoryId") {
                Some(Value::Null) | None => Value::Null,
                Some(value) => value.clone(),
            },
        );
        let has_expected = mutation.get("expectedUpdatedAt").is_some();
        out.insert("hasExpected".to_string(), Value::Bool(has_expected));
        out.insert(
            "expectedUpdatedAt".to_string(),
            match mutation.get("expectedUpdatedAt") {
                Some(Value::Null) | None => Value::Null,
                Some(value) => value.clone(),
            },
        );
        prepared.push(Value::Object(out));
    }
    let entries = project_memory_entries(&changed_elsewhere, &initial, &prepared, &reserved)?;
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    Ok(Value::Object(result))
}

fn project_memory_entries(
    changed: &[String],
    initial: &[Value],
    mutations: &[Value],
    reserved: &[String],
) -> Result<Vec<Value>, String> {
    let mut projected: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    for item in initial {
        let id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
        if changed.iter().any(|entry| entry == &id) {
            projected.push((id, None, None));
        } else {
            let text = item.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
            let updated_at = item.get("updatedAt").and_then(Value::as_str).map(str::to_string);
            projected.push((id, Some(text), updated_at));
        }
    }
    for mutation in mutations {
        let kind = mutation.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
        if kind == "selection" {
            continue;
        }
        let memory_id = mutation.get("memoryId").and_then(Value::as_str).map(str::to_string);
        if kind == "forget" {
            let id = memory_id.unwrap_or_default();
            let expected = mutation.get("expectedUpdatedAt").and_then(Value::as_str);
            if let Some(position) = projected.iter().position(|(key, _, _)| key == &id)
                && projected[position].2.as_deref() == expected
            {
                projected.remove(position);
            }
            continue;
        }
        let text = mutation.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
        let same = projected
            .iter()
            .find(|(_, value, _)| value.as_deref() == Some(text.as_str()))
            .map(|(key, _, _)| key.clone());
        let Some(id) = memory_id else {
            if same.is_none() {
                let call_id = mutation.get("callId").and_then(Value::as_str).ok_or_else(invalid)?;
                projected.push((format!("staged:{call_id}"), Some(text), None));
            }
            continue;
        };
        let Some(position) = projected.iter().position(|(key, _, _)| key == &id) else {
            continue;
        };
        if changed.iter().any(|entry| entry == &id) {
            continue;
        }
        let current_updated = projected[position].2.clone();
        let has_expected = mutation.get("hasExpected").and_then(Value::as_bool).unwrap_or(false);
        let expected = mutation.get("expectedUpdatedAt").and_then(Value::as_str);
        if current_updated.is_some() && has_expected && current_updated.as_deref() != expected {
            continue;
        }
        if let Some(same_id) = same
            && same_id != id
        {
            projected.remove(position);
        } else {
            projected[position] = (id, Some(text), None);
        }
    }
    for call_id in reserved {
        projected.push((format!("reserved:{call_id}"), None, None));
    }
    Ok(projected
        .into_iter()
        .map(|(id, text, updated_at)| {
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(id));
            out.insert("text".to_string(), text.map_or(Value::Null, Value::String));
            out.insert("updatedAt".to_string(), updated_at.map_or(Value::Null, Value::String));
            Value::Object(out)
        })
        .collect())
}

fn fail_remember(key: &str) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("fail".to_string()));
    out.insert("key".to_string(), Value::String(key.to_string()));
    Ok(Value::Object(out))
}

fn remember_tool_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let args = record.get("args").and_then(Value::as_object);
    let text_raw = args.and_then(|item| item.get("text")).and_then(Value::as_str);
    let Some(text_value) = text_raw else {
        return fail_remember("textRequired");
    };
    if args.is_none() {
        return fail_remember("textRequired");
    }
    let trimmed = text_value.trim();
    if trimmed.is_empty() {
        return fail_remember("textRequired");
    }
    let text_len = trimmed.chars().count() as i64;
    let text_limit = record.get("textLimit").and_then(Value::as_i64).unwrap_or(0);
    if text_len > text_limit {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("failTooLong".to_string()));
        out.insert("textLength".to_string(), Value::from(text_len));
        return Ok(Value::Object(out));
    }
    let args_item = args.ok_or_else(invalid)?;
    let inclusion_value = args_item.get("inclusion");
    let inclusion_present = inclusion_value.is_some();
    let inclusion_string = inclusion_value.and_then(Value::as_str);
    if inclusion_present && !matches!(inclusion_string, Some("essential" | "searchable")) {
        return fail_remember("inclusionInvalid");
    }
    let site_field = record.get("site");
    let args_site = args_item.get("site");
    let site_invalid = (args_site.is_some() && !args_site.is_some_and(Value::is_string))
        || matches!(site_field, Some(Value::Null));
    if site_invalid {
        return fail_remember("siteInvalid");
    }
    let memory_id_raw = args_item.get("memoryId");
    let memory_id = memory_id_raw.and_then(Value::as_str).filter(|id| !id.is_empty());
    let identifier_limit = record.get("identifierLimit").and_then(Value::as_u64).unwrap_or(0) as usize;
    let memory_id_invalid = memory_id_raw.is_some()
        && (memory_id_raw.and_then(Value::as_str).is_none()
            || memory_id_raw
                .and_then(Value::as_str)
                .is_some_and(|id| id.encode_utf16().count() == 0 || id.encode_utf16().count() > identifier_limit));
    if memory_id_invalid {
        return fail_remember("memoryIdInvalid");
    }
    let current = match record.get("current") {
        Some(Value::Object(current)) => Some(current),
        _ => None,
    };
    let memory_id_present = memory_id.is_some();
    if memory_id_present && current.is_none() {
        return fail_remember("memoryGone");
    }
    let duplicate_value = record.get("duplicateId");
    let duplicate_id = duplicate_value.and_then(Value::as_str);
    let duplicate_exists = duplicate_value.is_some_and(|value| !value.is_null());
    let source_selection = record.get("sourceSelection").and_then(Value::as_object);
    let duplicate_selection = record.get("duplicateSelection").and_then(Value::as_object);
    let source_user_controlled = source_selection
        .and_then(|item| item.get("userControlled"))
        .and_then(Value::as_bool)
        == Some(true);
    let duplicate_user_controlled = duplicate_selection
        .and_then(|item| item.get("userControlled"))
        .and_then(Value::as_bool)
        == Some(true);
    let selection = duplicate_selection.or(source_selection);
    let selection_user_controlled = duplicate_user_controlled || source_user_controlled;
    let selection_inclusion = selection.and_then(|item| item.get("inclusion")).and_then(Value::as_str);
    let inclusion_differs = inclusion_value.is_some()
        && selection.is_some()
        && inclusion_value != selection.and_then(|item| item.get("inclusion"));
    if duplicate_exists && source_user_controlled {
        return fail_remember("userControlled");
    }
    if selection_user_controlled && inclusion_present && inclusion_differs {
        return fail_remember("userControlled");
    }
    if !memory_id_present && duplicate_exists && selection_user_controlled {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("unchanged".to_string()));
        out.insert(
            "memoryId".to_string(),
            Value::String(duplicate_id.unwrap_or("").to_string()),
        );
        out.insert(
            "inclusion".to_string(),
            Value::String(selection_inclusion.unwrap_or("searchable").to_string()),
        );
        return Ok(Value::Object(out));
    }
    let selected_in_essentials = record.get("selectedInEssentials").and_then(Value::as_bool) == Some(true);
    let intended = if inclusion_present {
        inclusion_string.unwrap_or("searchable").to_string()
    } else if selection_user_controlled {
        selection_inclusion.unwrap_or("searchable").to_string()
    } else if selected_in_essentials {
        "essential".to_string()
    } else {
        "searchable".to_string()
    };
    let essential_over_budget = record.get("essentialOverBudget").and_then(Value::as_bool) == Some(true);
    let source_inclusion_essential = source_selection
        .and_then(|item| item.get("inclusion"))
        .and_then(Value::as_str)
        == Some("essential");
    let mut inclusion = intended.clone();
    if inclusion == "essential" && essential_over_budget {
        if memory_id_present && source_inclusion_essential {
            return fail_remember("essentialBudget");
        }
        inclusion = "searchable".to_string();
    }
    if !memory_id_present {
        let saved = record.get("projectedSize").and_then(Value::as_i64).unwrap_or(0);
        let limit = record.get("memoryLimit").and_then(Value::as_i64).unwrap_or(0);
        let projected_has_text = record.get("projectedHasText").and_then(Value::as_bool) == Some(true);
        if saved >= limit && !projected_has_text {
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String("failLimit".to_string()));
            out.insert(
                "key".to_string(),
                Value::String(
                    if saved > limit {
                        "error.backend.agentMemoryLimitExceeded"
                    } else {
                        "error.backend.agentMemoryLimitReached"
                    }
                    .to_string(),
                ),
            );
            out.insert("saved".to_string(), Value::from(saved));
            out.insert("limit".to_string(), Value::from(limit));
            return Ok(Value::Object(out));
        }
    }
    let site_value = record.get("site");
    let site_truthy = site_value.is_some_and(js_truthy);
    let mut mutation = Map::new();
    mutation.insert(
        "callId".to_string(),
        record.get("callId").cloned().unwrap_or(Value::Null),
    );
    mutation.insert("type".to_string(), Value::String("remember".to_string()));
    mutation.insert(
        "agentId".to_string(),
        record.get("agentId").cloned().unwrap_or(Value::Null),
    );
    mutation.insert(
        "epoch".to_string(),
        record.get("epoch").cloned().unwrap_or(Value::Null),
    );
    if let Some(memory_id) = memory_id {
        mutation.insert("memoryId".to_string(), Value::String(memory_id.to_string()));
    }
    mutation.insert(
        "text".to_string(),
        record.get("trimmedText").cloned().unwrap_or(Value::Null),
    );
    mutation.insert(
        "sourceTurnId".to_string(),
        record.get("turnId").cloned().unwrap_or(Value::Null),
    );
    if memory_id.is_some() {
        mutation.insert(
            "expectedUpdatedAt".to_string(),
            current
                .and_then(|item| item.get("updatedAt"))
                .cloned()
                .unwrap_or(Value::Null),
        );
    }
    if let Some(selection_item) = source_selection
        && let Some(revision) = selection_item.get("revision")
    {
        mutation.insert("expectedSelectionRevision".to_string(), revision.clone());
    }
    if duplicate_exists
        && let Some(duplicate_item) = duplicate_selection
        && let Some(revision) = duplicate_item.get("revision")
    {
        let mut duplicate = Map::new();
        duplicate.insert(
            "memoryId".to_string(),
            Value::String(duplicate_id.unwrap_or("").to_string()),
        );
        duplicate.insert("expectedRevision".to_string(), revision.clone());
        mutation.insert("duplicate".to_string(), Value::Object(duplicate));
    }
    mutation.insert("inclusion".to_string(), Value::String(inclusion.clone()));
    if site_truthy
        && let Some(site) = site_value
    {
        mutation.insert("site".to_string(), site.clone());
    }
    let mut response = Map::new();
    response.insert(
        "memoryId".to_string(),
        memory_id.map_or(Value::Null, |id| Value::String(id.to_string())),
    );
    response.insert("inclusion".to_string(), Value::String(inclusion.clone()));
    if site_truthy
        && let Some(site) = site_value
    {
        response.insert("site".to_string(), site.clone());
    }
    if inclusion != intended
        && let Some(note) = record.get("noteText").and_then(Value::as_str)
    {
        response.insert("note".to_string(), Value::String(note.to_string()));
    }
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("stage".to_string()));
    out.insert("mutation".to_string(), Value::Object(mutation));
    out.insert("response".to_string(), Value::Object(response));
    Ok(Value::Object(out))
}

fn forget_tool_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let args = record.get("args").and_then(Value::as_object);
    let identifier_limit = record.get("identifierLimit").and_then(Value::as_u64).unwrap_or(0) as usize;
    let memory_id = args.and_then(|item| item.get("memoryId")).and_then(Value::as_str);
    let args_valid = memory_id.is_some_and(|id| {
        let length = id.encode_utf16().count();
        length > 0 && length <= identifier_limit
    });
    let current = match record.get("current") {
        Some(Value::Object(item)) => Some(item),
        _ => None,
    };
    let selection = record.get("selection").and_then(Value::as_object);
    let action = if !args_valid {
        "memoryIdRequired"
    } else if current.is_none() {
        "memoryGone"
    } else if selection
        .and_then(|item| item.get("userControlled"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        "userControlled"
    } else {
        "stage"
    };
    if action != "stage" {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("fail".to_string()));
        out.insert("action".to_string(), Value::String(action.to_string()));
        return Ok(Value::Object(out));
    }
    let current_item = current.ok_or_else(invalid)?;
    let current_id = current_item.get("id").cloned().unwrap_or(Value::Null);
    let mut mutation = Map::new();
    mutation.insert(
        "callId".to_string(),
        record.get("callId").cloned().unwrap_or(Value::Null),
    );
    mutation.insert("type".to_string(), Value::String("forget".to_string()));
    mutation.insert(
        "agentId".to_string(),
        record.get("agentId").cloned().unwrap_or(Value::Null),
    );
    mutation.insert(
        "epoch".to_string(),
        record.get("epoch").cloned().unwrap_or(Value::Null),
    );
    mutation.insert("memoryId".to_string(), current_id.clone());
    if let Some(updated_at) = current_item.get("updatedAt") {
        mutation.insert("expectedUpdatedAt".to_string(), updated_at.clone());
    }
    mutation.insert(
        "expectedSelectionRevision".to_string(),
        selection
            .and_then(|item| item.get("revision"))
            .cloned()
            .unwrap_or_else(|| Value::from(-1)),
    );
    let mut response = Map::new();
    response.insert("memoryId".to_string(), current_id);
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("stage".to_string()));
    out.insert("mutation".to_string(), Value::Object(mutation));
    out.insert("response".to_string(), Value::Object(response));
    Ok(Value::Object(out))
}

fn review_apply_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let raw_operations = record.get("operations").and_then(Value::as_array).ok_or_else(invalid)?;
    let entries = record.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
    let base_entries = record.get("baseEntries").and_then(Value::as_array).ok_or_else(invalid)?;
    let current_entries = record.get("currentEntries").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut changed: Vec<String> = Vec::new();
    for operation in raw_operations {
        let Some(item) = operation.as_object() else {
            return Err(invalid());
        };
        if item.get("type").and_then(Value::as_str) != Some("add")
            && let Some(memory_id) = item.get("memoryId").and_then(Value::as_str)
            && !changed.iter().any(|seen| seen == memory_id)
        {
            changed.push(memory_id.to_string());
        }
    }
    let mut saved_texts: Vec<String> = Vec::new();
    for entry in entries {
        let item = entry.as_object().ok_or_else(invalid)?;
        let id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        if changed.iter().any(|seen| seen == id) {
            continue;
        }
        if let Some(Value::String(text)) = item.get("normalizedText") {
            saved_texts.push(text.clone());
        }
    }
    let synthesized: Vec<Value> = raw_operations
        .iter()
        .map(|operation| {
            let Some(item) = operation.as_object() else {
                return operation.clone();
            };
            let kind = item.get("type").and_then(Value::as_str).unwrap_or("").to_string();
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String(kind.clone()));
            match kind.as_str() {
                "add" => {
                    out.insert("memoryId".to_string(), Value::Null);
                    out.insert("text".to_string(), item.get("text").cloned().unwrap_or(Value::Null));
                    out.insert(
                        "inclusion".to_string(),
                        item.get("inclusion").cloned().unwrap_or(Value::Null),
                    );
                    out.insert(
                        "normalizedText".to_string(),
                        item.get("text").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("site".to_string(), review_site_value(item.get("site")));
                }
                "forget" => {
                    out.insert(
                        "memoryId".to_string(),
                        item.get("memoryId").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("text".to_string(), Value::Null);
                    out.insert("inclusion".to_string(), Value::Null);
                    out.insert("normalizedText".to_string(), Value::Null);
                    out.insert("site".to_string(), Value::Object(Map::new()));
                }
                _ => {
                    out.insert(
                        "memoryId".to_string(),
                        item.get("memoryId").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("text".to_string(), item.get("text").cloned().unwrap_or(Value::Null));
                    out.insert("inclusion".to_string(), Value::Null);
                    out.insert("normalizedText".to_string(), Value::Null);
                    out.insert("site".to_string(), review_site_value(item.get("site")));
                }
            }
            Value::Object(out)
        })
        .collect();
    let mut base: Map<String, Value> = Map::new();
    for entry in base_entries {
        let item = entry.as_object().ok_or_else(invalid)?;
        let memory_id = item.get("memoryId").and_then(Value::as_str).ok_or_else(invalid)?;
        let mut value = Map::new();
        value.insert(
            "userControlled".to_string(),
            item.get("userControlled").cloned().unwrap_or(Value::Null),
        );
        value.insert("origin".to_string(), item.get("origin").cloned().unwrap_or(Value::Null));
        value.insert(
            "updatedAt".to_string(),
            item.get("updatedAt").cloned().unwrap_or(Value::Null),
        );
        base.insert(memory_id.to_string(), Value::Object(value));
    }
    let mut current: Map<String, Value> = Map::new();
    for entry in current_entries {
        let item = entry.as_object().ok_or_else(invalid)?;
        let memory_id = item.get("memoryId").and_then(Value::as_str).ok_or_else(invalid)?;
        current.insert(
            memory_id.to_string(),
            item.get("updatedAt").cloned().unwrap_or(Value::Null),
        );
    }
    let saved: HashSet<String> = saved_texts.into_iter().collect();
    let mut ordered: Vec<&Map<String, Value>> = Vec::new();
    for kind in ["forget", "update", "add"] {
        for operation in &synthesized {
            let item = operation.as_object().ok_or_else(invalid)?;
            if item.get("type").and_then(Value::as_str) == Some(kind) {
                ordered.push(item);
            }
        }
    }
    let mut calls: Vec<Value> = Vec::new();
    for (index, operation) in ordered.iter().enumerate() {
        let kind = operation.get("type").and_then(Value::as_str).unwrap_or("");
        let mut arguments = Map::new();
        if kind == "add" {
            let normalized = operation.get("normalizedText").and_then(Value::as_str).unwrap_or("");
            if saved.contains(normalized) {
                continue;
            }
            arguments.insert(
                "text".to_string(),
                Value::String(operation.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
            );
            if let Some(inclusion) = operation.get("inclusion") {
                arguments.insert("inclusion".to_string(), inclusion.clone());
            }
            merge_site(&mut arguments, operation);
        } else {
            let Some(memory_id) = operation.get("memoryId").and_then(Value::as_str) else {
                continue;
            };
            let Some(entry) = base.get(memory_id).and_then(Value::as_object) else {
                continue;
            };
            if entry.get("userControlled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if entry.get("origin").and_then(Value::as_str) == Some("manual") {
                continue;
            }
            let entry_updated = entry.get("updatedAt").and_then(Value::as_str);
            let current_updated = current.get(memory_id).and_then(Value::as_str);
            if current_updated != entry_updated {
                continue;
            }
            arguments.insert("memoryId".to_string(), Value::String(memory_id.to_string()));
            if kind == "update" {
                arguments.insert(
                    "text".to_string(),
                    Value::String(operation.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
                );
                merge_site(&mut arguments, operation);
            }
        }
        let mut call = Map::new();
        call.insert("index".to_string(), Value::from(index as u64));
        call.insert(
            "tool".to_string(),
            Value::String(if kind == "forget" { "forget_memory" } else { "remember" }.to_string()),
        );
        call.insert("arguments".to_string(), Value::Object(arguments));
        calls.push(Value::Object(call));
    }
    let mut out = Map::new();
    out.insert("calls".to_string(), Value::Array(calls));
    Ok(Value::Object(out))
}

fn lookup_memory<'a>(memories: &'a [Value], id: &str) -> Option<&'a Map<String, Value>> {
    memories
        .iter()
        .filter_map(Value::as_object)
        .find(|memory| memory.get("id").and_then(Value::as_str) == Some(id))
}

fn lookup_selection<'a>(selections: &'a [Value], memory_id: &str) -> Option<&'a Map<String, Value>> {
    selections
        .iter()
        .filter_map(Value::as_object)
        .find(|selection| selection.get("memoryId").and_then(Value::as_str) == Some(memory_id))
}

fn skip_pre_result() -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("skip".to_string(), Value::Bool(true));
    out.insert("preInclusion".to_string(), Value::Null);
    Ok(Value::Object(out))
}

fn commit_remember_pre(record: &Map<String, Value>) -> Result<Value, String> {
    let mutation = record.get("mutation").and_then(Value::as_object).ok_or_else(invalid)?;
    let memories = record.get("memories").and_then(Value::as_array).ok_or_else(invalid)?;
    let selections = record.get("selections").and_then(Value::as_array).ok_or_else(invalid)?;
    let created: Vec<&str> = record
        .get("createdMemories")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let duplicate = memories.iter().filter_map(Value::as_object).find(|memory| {
        memory.get("id") != mutation.get("memoryId") && memory.get("text") == mutation.get("text")
    });
    let duplicate_id = duplicate.and_then(|memory| memory.get("id")).and_then(Value::as_str);
    let duplicate_selection = duplicate_id.and_then(|id| lookup_selection(selections, id));
    let mutation_memory_id = mutation
        .get("memoryId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    let has_mutation_memory_id = mutation.get("memoryId").is_some_and(js_truthy);
    let current_for_native = mutation_memory_id.and_then(|id| lookup_memory(memories, id));
    let selection_for_native = mutation_memory_id.and_then(|id| lookup_selection(selections, id));
    let duplicate_field = mutation.get("duplicate").and_then(Value::as_object);
    let has_mutation_duplicate = mutation.get("duplicate").is_some_and(js_truthy);
    let duplicate_present = duplicate.is_some();
    let duplicate_in_created = duplicate_id.is_some_and(|id| created.contains(&id));
    let duplicate_selection_revision = duplicate_selection
        .and_then(|selection| selection.get("revision"))
        .and_then(Value::as_f64);
    let duplicate_selection_user_controlled = duplicate_selection
        .and_then(|selection| selection.get("userControlled"))
        .and_then(Value::as_bool)
        == Some(true);
    let duplicate_selection_inclusion = duplicate_selection
        .and_then(|selection| selection.get("inclusion"))
        .and_then(Value::as_str);
    let mutation_inclusion = mutation.get("inclusion").and_then(Value::as_str);
    let current_present = current_for_native.is_some();
    let selection_present = selection_for_native.is_some();
    let selection_revision = selection_for_native
        .and_then(|selection| selection.get("revision"))
        .and_then(Value::as_f64);
    let expected_selection_revision = mutation
        .get("expectedSelectionRevision")
        .and_then(Value::as_f64)
        .unwrap_or(-1.0);
    let selection_user_controlled = selection_for_native
        .and_then(|selection| selection.get("userControlled"))
        .and_then(Value::as_bool)
        == Some(true);
    let skip_duplicate = if has_mutation_duplicate {
        let wanted_id = duplicate_field.and_then(|item| item.get("memoryId")).and_then(Value::as_str);
        let wanted_revision = duplicate_field
            .and_then(|item| item.get("expectedRevision"))
            .and_then(Value::as_f64);
        !(duplicate_id.is_some()
            && duplicate_id == wanted_id
            && duplicate_selection_revision.is_some()
            && duplicate_selection_revision == wanted_revision)
    } else {
        duplicate_present && !duplicate_in_created
    };
    let skip_user_controlled = duplicate_selection_user_controlled
        && duplicate_selection_inclusion != mutation_inclusion;
    let skip_selection = has_mutation_memory_id
        && (!current_present
            || !selection_present
            || selection_revision != Some(expected_selection_revision)
            || (duplicate_present && selection_user_controlled));
    if skip_duplicate || skip_user_controlled || skip_selection {
        return skip_pre_result();
    }
    let mut pre_inclusion = Value::Null;
    if has_mutation_memory_id {
        let Some(current) = current_for_native else {
            return skip_pre_result();
        };
        let Some(selection) = selection_for_native else {
            return skip_pre_result();
        };
        if selection.get("revision") != mutation.get("expectedSelectionRevision") {
            return skip_pre_result();
        }
        if duplicate_present && selection_user_controlled {
            return skip_pre_result();
        }
        if mutation_inclusion == Some("searchable")
            && selection.get("inclusion").and_then(Value::as_str) == Some("essential")
        {
            let mut inclusion = Map::new();
            inclusion.insert(
                "memoryId".to_string(),
                current.get("id").cloned().unwrap_or(Value::Null),
            );
            inclusion.insert("inclusion".to_string(), Value::String("searchable".to_string()));
            inclusion.insert(
                "expectedRevision".to_string(),
                selection.get("revision").cloned().unwrap_or(Value::Null),
            );
            pre_inclusion = Value::Object(inclusion);
        }
    }
    let mut out = Map::new();
    out.insert("skip".to_string(), Value::Bool(false));
    out.insert("preInclusion".to_string(), pre_inclusion);
    Ok(Value::Object(out))
}

fn commit_remember_post(record: &Map<String, Value>) -> Result<Value, String> {
    let mutation_inclusion = record.get("mutationInclusion").and_then(Value::as_str);
    let selection = record.get("selection").and_then(Value::as_object);
    let mut apply = false;
    if let Some(selection) = selection {
        let selection_inclusion = selection.get("inclusion").and_then(Value::as_str);
        let selection_user_controlled = selection.get("userControlled").and_then(Value::as_bool) == Some(true);
        if !selection_user_controlled && selection_inclusion != mutation_inclusion {
            if mutation_inclusion == Some("essential") {
                let mut entries: Vec<Value> = record
                    .get("essential")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if let Some(memory) = record.get("memory") {
                    entries.push(memory.clone());
                }
                let budget = record.get("budget").and_then(Value::as_u64).unwrap_or(8192);
                if essential_bytes_of_memories(&entries)? <= budget {
                    apply = true;
                }
            } else {
                apply = true;
            }
        }
    }
    let mut out = Map::new();
    out.insert("setInclusion".to_string(), Value::Bool(apply));
    Ok(Value::Object(out))
}

fn refused_changes_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let mutation = record.get("mutation").and_then(Value::as_object).ok_or_else(invalid)?;
    let kind = mutation.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
    if kind == "selection" {
        return changes_result(Vec::new());
    }
    let previous_pair = match record.get("previous").and_then(Value::as_object) {
        Some(previous) => Some((
            previous.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
            previous.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
        )),
        None => None,
    };
    if kind == "forget" {
        let exists = record.get("previousExists").and_then(Value::as_bool).unwrap_or(false);
        return match previous_pair {
            Some((id, text)) if exists => changes_result(vec![change(&id, "notChanged", &text, None)]),
            _ => changes_result(Vec::new()),
        };
    }
    let memories = record.get("memories").and_then(Value::as_array);
    let has_duplicate = kind == "remember"
        && memories.is_some_and(|items| {
            items.iter().any(|item| item.get("text") == mutation.get("text"))
        });
    if has_duplicate {
        return changes_result(Vec::new());
    }
    let memory_id = mutation.get("memoryId").and_then(Value::as_str);
    let duplicate_id = mutation
        .get("duplicate")
        .and_then(Value::as_object)
        .and_then(|duplicate| duplicate.get("memoryId"))
        .and_then(Value::as_str);
    let call_id = mutation.get("callId").and_then(Value::as_str).ok_or_else(invalid)?;
    let text = mutation.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
    let limit = record.get("identifierLimit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let raw_id = memory_id
        .or(duplicate_id)
        .map(str::to_string)
        .unwrap_or_else(|| format!("unsaved-{call_id}"));
    let sliced = slice_utf16(&raw_id, limit)?;
    changes_result(vec![change(&sliced, "notChanged", text, None)])
}

fn committed_changes_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let mutation = record.get("mutation").and_then(Value::as_object).ok_or_else(invalid)?;
    let kind = mutation.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
    if kind == "selection" {
        return changes_result(Vec::new());
    }
    let previous_pair = match record.get("previous").and_then(Value::as_object) {
        Some(previous) => Some((
            previous.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
            previous.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
        )),
        None => None,
    };
    if kind == "forget" {
        let current_exists = record.get("currentExists").and_then(Value::as_bool).unwrap_or(false);
        return match previous_pair {
            Some((id, text)) if !current_exists => changes_result(vec![change(&id, "forgotten", &text, None)]),
            _ => changes_result(Vec::new()),
        };
    }
    if let Some((_, previous_text)) = &previous_pair {
        let current_pair = match record.get("current").and_then(Value::as_object) {
            Some(current) => Some((
                current.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                current.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
            )),
            None => None,
        };
        return match current_pair {
            Some((id, text)) if text != *previous_text => {
                changes_result(vec![change(&id, "updated", &text, Some(previous_text))])
            }
            _ => changes_result(Vec::new()),
        };
    }
    let previous_ids: Option<Vec<String>> = match record.get("previousIds") {
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?,
        ),
        _ => None,
    };
    let memories = record.get("memories").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut changes: Vec<Value> = Vec::new();
    for memory in memories {
        let id = memory.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        let text = memory.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
        if previous_ids.as_ref().is_some_and(|ids| ids.iter().any(|seen| seen == id)) {
            continue;
        }
        changes.push(change(id, "saved", text, None));
    }
    changes_result(changes)
}

fn planned_context(record: &Map<String, Value>) -> Result<Value, String> {
    let mut all = parse_entries(record.get("all").ok_or_else(invalid)?)?;
    let mut selected = parse_entries(record.get("selected").ok_or_else(invalid)?)?;
    let pending = record.get("pending").and_then(Value::as_array).ok_or_else(invalid)?;
    for mutation in pending {
        let kind = mutation.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
        if kind == "selection" {
            let changes = mutation.get("changes").and_then(Value::as_array).ok_or_else(invalid)?;
            for item in changes {
                let memory_id = item.get("memoryId").and_then(Value::as_str).ok_or_else(invalid)?;
                if item.get("inclusion").and_then(Value::as_str) == Some("essential") {
                    if let Some(mut memory) = all.iter().find(|entry| entry.key == memory_id).cloned() {
                        memory.key = memory.id.clone();
                        map_set(&mut selected, memory);
                    } else {
                        map_delete(&mut selected, memory_id);
                    }
                } else {
                    map_delete(&mut selected, memory_id);
                }
            }
        } else if kind == "forget" {
            let memory_id = mutation.get("memoryId").and_then(Value::as_str).ok_or_else(invalid)?;
            map_delete(&mut selected, memory_id);
            map_delete(&mut all, memory_id);
        } else {
            let text = mutation.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            let memory_id = mutation.get("memoryId").and_then(Value::as_str).map(str::to_string);
            let call_id = mutation.get("callId").and_then(Value::as_str).ok_or_else(invalid)?;
            let duplicate = all
                .iter()
                .find(|entry| entry.text == text && Some(entry.id.as_str()) != memory_id.as_deref())
                .cloned();
            let key = duplicate
                .as_ref()
                .map(|entry| entry.key.clone())
                .or_else(|| memory_id.clone())
                .unwrap_or_else(|| format!("pending:{call_id}"));
            if duplicate.is_some() && memory_id.is_some() {
                let id = memory_id.clone().unwrap_or_default();
                map_delete(&mut selected, &id);
                map_delete(&mut all, &id);
            }
            let site = mutation
                .get("site")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| all.iter().find(|entry| entry.key == key).and_then(|entry| entry.site.clone()));
            let mut memory = duplicate.unwrap_or_else(|| MemoryEntryLite {
                key: key.clone(),
                id: memory_id.clone().unwrap_or_else(|| "00000000-0000-0000-0000-000000000000".to_string()),
                text: text.to_string(),
                origin: "automatic".to_string(),
                site: None,
            });
            memory.site = site;
            map_set(&mut all, memory.clone());
            if mutation.get("inclusion").and_then(Value::as_str) == Some("essential") {
                map_set(&mut selected, memory);
            } else {
                map_delete(&mut selected, &key);
            }
        }
    }
    let mut result = Map::new();
    result.insert("all".to_string(), Value::Array(all.iter().map(entry_value).collect()));
    result.insert(
        "essential".to_string(),
        Value::Array(selected.iter().map(entry_value).collect()),
    );
    Ok(Value::Object(result))
}

fn planned_context_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = record.get("agentId").and_then(Value::as_str).ok_or_else(invalid)?;
    let turn_id = record.get("turnId").and_then(Value::as_str).ok_or_else(invalid)?;
    let except_call_id = record.get("exceptCallId").and_then(Value::as_str).ok_or_else(invalid)?;
    let epoch = record.get("epoch").ok_or_else(invalid)?;
    let memories = record.get("memories").and_then(Value::as_array).ok_or_else(invalid)?;
    let selections = record.get("selections").and_then(Value::as_array).ok_or_else(invalid)?;
    let pending = record.get("pending").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut essential_ids: Vec<String> = Vec::new();
    for selection in selections {
        if selection.get("inclusion").and_then(Value::as_str) == Some("essential")
            && let Some(memory_id) = selection.get("memoryId").and_then(Value::as_str)
            && !essential_ids.iter().any(|seen| seen == memory_id)
        {
            essential_ids.push(memory_id.to_string());
        }
    }
    let build_rows = |only_essential: bool| -> Result<Vec<Value>, String> {
        let mut rows: Vec<(String, Value)> = Vec::new();
        for memory in memories {
            let item = memory.as_object().ok_or_else(invalid)?;
            let id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
            if only_essential && !essential_ids.iter().any(|seen| seen == id) {
                continue;
            }
            let mut out = Map::new();
            out.insert("key".to_string(), Value::String(id.to_string()));
            for key in ["id", "text", "origin"] {
                out.insert(key.to_string(), item.get(key).cloned().ok_or_else(invalid)?);
            }
            if let Some(Value::String(site)) = item.get("site") {
                out.insert("site".to_string(), Value::String(site.clone()));
            }
            let row = Value::Object(out);
            if let Some(existing) = rows.iter_mut().find(|(key, _)| key == id) {
                existing.1 = row;
            } else {
                rows.push((id.to_string(), row));
            }
        }
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    };
    let all_rows = build_rows(false)?;
    let essential_rows = build_rows(true)?;
    let mut filtered_pending: Vec<Value> = Vec::new();
    for mutation in pending {
        if mutation.get("agentId").and_then(Value::as_str) == Some(agent_id)
            && mutation.get("callId").and_then(Value::as_str) != Some(except_call_id)
            && mutation.get("epoch") == Some(epoch)
        {
            filtered_pending.push(mutation.clone());
        }
    }
    let mut input = Map::new();
    input.insert("all".to_string(), Value::Array(all_rows));
    input.insert("selected".to_string(), Value::Array(essential_rows));
    input.insert("pending".to_string(), Value::Array(filtered_pending));
    planned_context(&input)
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("rememberToolPlan") => remember_tool_plan(record),
        Some("forgetToolPlan") => forget_tool_plan(record),
        Some("reviewBasePlan") => review_base_plan(record),
        Some("reviewApplyPlan") => review_apply_plan(record),
        Some("projectedMemoriesPlan") => projected_memories_plan(record),
        Some("plannedContextPlan") => planned_context_plan(record),
        Some("commitRememberPre") => commit_remember_pre(record),
        Some("commitRememberPost") => commit_remember_post(record),
        Some("refusedChangesPlan") => refused_changes_plan(record),
        Some("committedChangesPlan") => committed_changes_plan(record),
        Some("validateText") => {
            let value = record
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = record
                .get("limit")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let trimmed = value.trim_matches(is_js_whitespace);
            let mut out = Map::new();
            if trimmed.is_empty() {
                out.insert("kind".to_string(), Value::String("required".to_string()));
            } else if trimmed.encode_utf16().count() as u64 > limit {
                out.insert("kind".to_string(), Value::String("tooLong".to_string()));
            } else {
                out.insert("kind".to_string(), Value::String("ok".to_string()));
                out.insert("text".to_string(), Value::String(trimmed.to_string()));
            }
            Ok(Value::Object(out))
        }
        Some("memoryRow") => {
            let row = record
                .get("row")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let origin = required_string(row, "origin")?;
            if origin != "automatic" && origin != "manual" {
                return Err("invalidRequest".to_string());
            }
            let source_turn_id = match row.get("source_turn_id") {
                Some(Value::String(text)) => Value::String(text.clone()),
                Some(Value::Null) => Value::Null,
                _ => return Err("invalidRequest".to_string()),
            };
            let site = match row.get("site") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => {
                    if text.is_empty() {
                        None
                    } else {
                        Some(Value::String(text.clone()))
                    }
                }
                Some(_) => return Err("invalidRequest".to_string()),
            };
            let mut memory = Map::new();
            memory.insert(
                "id".to_string(),
                Value::String(required_string(row, "memory_id")?),
            );
            memory.insert(
                "text".to_string(),
                Value::String(required_string(row, "text")?),
            );
            memory.insert("origin".to_string(), Value::String(origin));
            memory.insert("sourceTurnId".to_string(), source_turn_id);
            memory.insert(
                "createdAt".to_string(),
                Value::String(required_string(row, "created_at")?),
            );
            memory.insert(
                "updatedAt".to_string(),
                Value::String(required_string(row, "updated_at")?),
            );
            if let Some(site_value) = site {
                memory.insert("site".to_string(), site_value);
            }
            let mut out = Map::new();
            out.insert("memory".to_string(), Value::Object(memory));
            Ok(Value::Object(out))
        }
        Some("reviewSite") => {
            let mut out = Map::new();
            if let Some(Value::String(site)) = record.get("normalized") {
                out.insert("site".to_string(), Value::String(site.clone()));
            }
            Ok(Value::Object(out))
        }
        Some("addChanges") => {
            let entries = record
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let agent_id = record
                .get("agentId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let added = record
                .get("added")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut pairs: Vec<(String, Vec<Value>)> = Vec::new();
            for entry in entries {
                let pair = entry.as_array().ok_or_else(|| "invalidRequest".to_string())?;
                if pair.len() != 2 {
                    return Err("invalidRequest".to_string());
                }
                let key = pair[0].as_str().ok_or_else(|| "invalidRequest".to_string())?;
                let values = pair[1].as_array().ok_or_else(|| "invalidRequest".to_string())?;
                pairs.push((key.to_string(), values.clone()));
            }
            if !added.is_empty() {
                match pairs.iter().position(|(key, _)| key == agent_id) {
                    Some(position) => pairs[position].1.extend(added.iter().cloned()),
                    None => pairs.push((agent_id.to_string(), added.clone())),
                }
            }
            let mut result = Map::new();
            result.insert(
                "entries".to_string(),
                Value::Array(
                    pairs
                        .into_iter()
                        .map(|(key, values)| Value::Array(vec![Value::String(key), Value::Array(values)]))
                        .collect(),
                ),
            );
            Ok(Value::Object(result))
        }
        Some("foldMemoryText") => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut folded = String::new();
            let mut pending_space = false;
            for ch in text.chars() {
                let mapped = match ch {
                    '\u{2018}'..='\u{201F}' | '"' | '`' => '\'',
                    '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
                    ch if ch.is_whitespace() => {
                        pending_space = true;
                        continue;
                    }
                    other => other,
                };
                if pending_space && !folded.is_empty() {
                    folded.push(' ');
                }
                pending_space = false;
                folded.push(mapped);
            }
            let lowered = folded.to_lowercase();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(lowered));
            Ok(Value::Object(result))
        }
        Some("onlySimilarIndex") => {
            let folded_target = record
                .get("foldedTarget")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let folded_entries = record
                .get("foldedEntries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let matches: Vec<usize> = folded_entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.as_str() == Some(folded_target))
                .map(|(index, _)| index)
                .collect();
            let mut result = Map::new();
            result.insert(
                "index".to_string(),
                if matches.len() == 1 {
                    Value::from(matches[0] as u64)
                } else {
                    Value::Null
                },
            );
            Ok(Value::Object(result))
        }
        Some("deleteByTextKind") => {
            let exact = record.get("exactFound").and_then(Value::as_bool).unwrap_or(false);
            let ci = record.get("ciFound").and_then(Value::as_bool).unwrap_or(false);
            let has_similar = record.get("hasSimilar").and_then(Value::as_bool).unwrap_or(false);
            let kind = if exact {
                "exact"
            } else if ci {
                "ci"
            } else if has_similar {
                "similar"
            } else {
                "none"
            };
            let mut result = Map::new();
            result.insert("kind".to_string(), Value::String(kind.to_string()));
            Ok(Value::Object(result))
        }
        Some("unspacedTermPattern") => {
            let term = record.get("term").and_then(Value::as_str).ok_or_else(invalid)?;
            let has_unspaced = record.get("hasUnspaced").and_then(Value::as_bool).unwrap_or(false);
            let unspaced_class = record
                .get("unspacedClass")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let source = if has_unspaced {
                term.to_string()
            } else {
                let edge = format!("{unspaced_class}|[^\\p{{L}}\\p{{N}}\\p{{M}}]");
                format!("(?<={unspaced_class}){term}(?={edge}|$)|(?<={edge}|^){term}(?={unspaced_class})")
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(source));
            Ok(Value::Object(result))
        }
        Some("clampSearchLimit") => {
            let present = record.get("present").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            if !present {
                result.insert("value".to_string(), Value::Null);
            } else {
                let value = record.get("value").and_then(Value::as_i64).ok_or_else(invalid)?;
                result.insert("value".to_string(), Value::from(value.clamp(1, 10)));
            }
            Ok(Value::Object(result))
        }
        Some("recallTrimCount") => {
            let lengths = record
                .get("lengths")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let budget = record.get("budget").and_then(Value::as_f64).ok_or_else(invalid)?;
            let mut values: Vec<f64> = Vec::new();
            for item in lengths {
                values.push(item.as_f64().ok_or_else(invalid)?);
            }
            let mut count = values.len().saturating_sub(1);
            while count > 0 && values.get(count).is_some_and(|length| *length > budget) {
                count -= 1;
            }
            let mut result = Map::new();
            result.insert("count".to_string(), Value::from(count as u64));
            Ok(Value::Object(result))
        }
        Some("refusedChanges") => {
            let kind = record.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
            if kind == "selection" {
                return changes_result(Vec::new());
            }
            let previous_pair = match record.get("previous") {
                Some(Value::Object(item)) => Some((
                    item.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                    item.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                )),
                _ => None,
            };
            if kind == "forget" {
                let exists = record.get("previousExists").and_then(Value::as_bool).unwrap_or(false);
                return match previous_pair {
                    Some((id, text)) if exists => changes_result(vec![change(&id, "notChanged", &text, None)]),
                    _ => changes_result(Vec::new()),
                };
            }
            if record.get("hasDuplicateText").and_then(Value::as_bool).unwrap_or(false) {
                return changes_result(Vec::new());
            }
            let memory_id = record.get("memoryId").and_then(Value::as_str).map(str::to_string);
            let duplicate_id = record.get("duplicateMemoryId").and_then(Value::as_str).map(str::to_string);
            let call_id = record.get("callId").and_then(Value::as_str).ok_or_else(invalid)?;
            let text = record.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            let limit = record.get("identifierLimit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let raw_id = memory_id.or(duplicate_id).unwrap_or_else(|| format!("unsaved-{call_id}"));
            let sliced = slice_utf16(&raw_id, limit)?;
            changes_result(vec![change(&sliced, "notChanged", text, None)])
        }
        Some("committedChanges") => {
            let kind = record.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
            if kind == "selection" {
                return changes_result(Vec::new());
            }
            let previous_pair = match record.get("previous") {
                Some(Value::Object(item)) => Some((
                    item.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                    item.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                )),
                _ => None,
            };
            if kind == "forget" {
                let current_exists = record.get("currentExists").and_then(Value::as_bool).unwrap_or(false);
                return match previous_pair {
                    Some((id, text)) if !current_exists => {
                        changes_result(vec![change(&id, "forgotten", &text, None)])
                    }
                    _ => changes_result(Vec::new()),
                };
            }
            if let Some((_, previous_text)) = &previous_pair {
                let current = match record.get("current") {
                    Some(Value::Object(item)) => Some((
                        item.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                        item.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                    )),
                    _ => None,
                };
                return match current {
                    Some((id, text)) if text != *previous_text => {
                        changes_result(vec![change(&id, "updated", &text, Some(previous_text))])
                    }
                    _ => changes_result(Vec::new()),
                };
            }
            let previous_ids: Option<Vec<String>> = match record.get("previousIds") {
                Some(Value::Array(items)) => Some(
                    items
                        .iter()
                        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                        .collect::<Result<Vec<_>, String>>()?,
                ),
                _ => None,
            };
            let memories = parse_entries(record.get("newMemories").ok_or_else(invalid)?)?;
            let changes: Vec<Value> = memories
                .iter()
                .filter(|memory| previous_ids.as_ref().is_none_or(|ids| !ids.contains(&memory.id)))
                .map(|memory| change(&memory.id, "saved", &memory.text, None))
                .collect();
            changes_result(changes)
        }
        Some("plannedContext") => planned_context(record),
        Some("projectedMemories") => {
            let changed: Vec<String> = match record.get("changedElsewhere") {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                    .collect::<Result<Vec<_>, String>>()?,
                _ => Vec::new(),
            };
            let initial = record.get("memories").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut projected: Vec<(String, Option<String>, Option<String>)> = Vec::new();
            for item in initial {
                let id = item.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
                if changed.contains(&id) {
                    projected.push((id, None, None));
                } else {
                    let text = item.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
                    let updated_at = item.get("updatedAt").and_then(Value::as_str).map(str::to_string);
                    projected.push((id, Some(text), updated_at));
                }
            }
            let mutations = record.get("mutations").and_then(Value::as_array).ok_or_else(invalid)?;
            for mutation in mutations {
                let kind = mutation.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
                if kind == "selection" {
                    continue;
                }
                let memory_id = mutation.get("memoryId").and_then(Value::as_str).map(str::to_string);
                if kind == "forget" {
                    let id = memory_id.clone().unwrap_or_default();
                    let expected = mutation.get("expectedUpdatedAt").and_then(Value::as_str);
                    if let Some(position) = projected.iter().position(|(key, _, _)| key == &id)
                        && projected[position].2.as_deref() == expected
                    {
                        projected.remove(position);
                    }
                    continue;
                }
                let text = mutation.get("text").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
                let same = projected
                    .iter()
                    .find(|(_, value, _)| value.as_deref() == Some(text.as_str()))
                    .map(|(key, _, _)| key.clone());
                let Some(id) = memory_id else {
                    if same.is_none() {
                        let call_id = mutation.get("callId").and_then(Value::as_str).ok_or_else(invalid)?;
                        projected.push((format!("staged:{call_id}"), Some(text), None));
                    }
                    continue;
                };
                let Some(position) = projected.iter().position(|(key, _, _)| key == &id) else {
                    continue;
                };
                if changed.contains(&id) {
                    continue;
                }
                let current_updated = projected[position].2.clone();
                let has_expected = mutation.get("hasExpected").and_then(Value::as_bool).unwrap_or(false);
                let expected = mutation.get("expectedUpdatedAt").and_then(Value::as_str);
                if current_updated.is_some() && has_expected && current_updated.as_deref() != expected {
                    continue;
                }
                if let Some(same_id) = same
                    && same_id != id
                {
                    projected.remove(position);
                } else {
                    projected[position] = (id, Some(text), None);
                }
            }
            if let Some(Value::Array(reserved)) = record.get("reservedCallIds") {
                for item in reserved {
                    let call_id = item.as_str().ok_or_else(invalid)?;
                    projected.push((format!("reserved:{call_id}"), None, None));
                }
            }
            let entries: Vec<Value> = projected
                .into_iter()
                .map(|(id, text, updated_at)| {
                    let mut out = Map::new();
                    out.insert("id".to_string(), Value::String(id));
                    out.insert("text".to_string(), text.map_or(Value::Null, Value::String));
                    out.insert("updatedAt".to_string(), updated_at.map_or(Value::Null, Value::String));
                    Value::Object(out)
                })
                .collect();
            let mut result = Map::new();
            result.insert("entries".to_string(), Value::Array(entries));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_memory_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_memory_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
