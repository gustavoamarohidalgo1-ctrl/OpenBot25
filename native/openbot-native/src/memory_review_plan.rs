use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::CStr;
use std::ffi::c_char;

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn merge_site(arguments: &mut Map<String, Value>, operation: &Map<String, Value>) {
    if let Some(Value::Object(site)) = operation.get("site") {
        for (key, value) in site {
            arguments.insert(key.clone(), value.clone());
        }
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
        let mut i = 1;
        while i < bytes.len() {
            let byte = bytes[i];
            if byte == b':' {
                has_scheme = bytes.get(i + 1) == Some(&b'/') && bytes.get(i + 2) == Some(&b'/');
                break;
            }
            if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
                break;
            }
            i += 1;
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

fn memory_review_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "epochMatches") {
        return Ok(Value::Array(Vec::new()));
    }
    let raw_operations = input
        .get("operations")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let synthesized: Vec<Value> = raw_operations
        .iter()
        .map(|operation| {
            let Some(record) = operation.as_object() else {
                return operation.clone();
            };
            let kind = text_of(record, "type").unwrap_or("").to_string();
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String(kind.clone()));
            match kind.as_str() {
                "add" => {
                    out.insert("memoryId".to_string(), Value::Null);
                    out.insert(
                        "text".to_string(),
                        record.get("text").cloned().unwrap_or(Value::Null),
                    );
                    out.insert(
                        "inclusion".to_string(),
                        record.get("inclusion").cloned().unwrap_or(Value::Null),
                    );
                    out.insert(
                        "normalizedText".to_string(),
                        record.get("text").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("site".to_string(), review_site_value(record.get("site")));
                }
                "forget" => {
                    out.insert(
                        "memoryId".to_string(),
                        record.get("memoryId").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("text".to_string(), Value::Null);
                    out.insert("inclusion".to_string(), Value::Null);
                    out.insert("normalizedText".to_string(), Value::Null);
                    out.insert("site".to_string(), Value::Object(Map::new()));
                }
                _ => {
                    out.insert(
                        "memoryId".to_string(),
                        record.get("memoryId").cloned().unwrap_or(Value::Null),
                    );
                    out.insert(
                        "text".to_string(),
                        record.get("text").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("inclusion".to_string(), Value::Null);
                    out.insert("normalizedText".to_string(), Value::Null);
                    out.insert("site".to_string(), review_site_value(record.get("site")));
                }
            }
            Value::Object(out)
        })
        .collect();
    let operations = &synthesized;
    let base_owned: Map<String, Value> = match input.get("base") {
        Some(Value::Object(map)) => map.clone(),
        _ => {
            let entries = input
                .get("baseEntries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut map = Map::new();
            for entry in entries {
                let Some(record) = entry.as_object() else {
                    return Err(invalid());
                };
                let Some(memory_id) = text_of(record, "memoryId") else {
                    return Err(invalid());
                };
                let mut value = Map::new();
                value.insert(
                    "userControlled".to_string(),
                    record.get("userControlled").cloned().unwrap_or(Value::Null),
                );
                value.insert("origin".to_string(), record.get("origin").cloned().unwrap_or(Value::Null));
                value.insert(
                    "updatedAt".to_string(),
                    record.get("updatedAt").cloned().unwrap_or(Value::Null),
                );
                map.insert(memory_id.to_string(), Value::Object(value));
            }
            map
        }
    };
    let base = &base_owned;
    let current = input
        .get("currentUpdatedAt")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let saved_texts: HashSet<String> = input
        .get("savedTexts")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let mut ordered: Vec<&Map<String, Value>> = Vec::new();
    for kind in ["forget", "update", "add"] {
        for operation in operations {
            let Some(record) = operation.as_object() else {
                return Err(invalid());
            };
            if text_of(record, "type") == Some(kind) {
                ordered.push(record);
            }
        }
    }
    let mut calls: Vec<Value> = Vec::new();
    for (index, operation) in ordered.iter().enumerate() {
        let kind = text_of(operation, "type").unwrap_or("");
        let mut arguments = Map::new();
        if kind == "add" {
            let normalized = text_of(operation, "normalizedText").unwrap_or("");
            if saved_texts.contains(normalized) {
                continue;
            }
            arguments.insert(
                "text".to_string(),
                Value::String(text_of(operation, "text").unwrap_or("").to_string()),
            );
            if let Some(inclusion) = operation.get("inclusion") {
                arguments.insert("inclusion".to_string(), inclusion.clone());
            }
            merge_site(&mut arguments, operation);
        } else {
            let Some(memory_id) = text_of(operation, "memoryId") else {
                continue;
            };
            let Some(entry) = base.get(memory_id).and_then(Value::as_object) else {
                continue;
            };
            if flag(entry, "userControlled") {
                continue;
            }
            if text_of(entry, "origin") == Some("manual") {
                continue;
            }
            let entry_updated = text_of(entry, "updatedAt");
            let current_updated = current.get(memory_id).and_then(Value::as_str);
            if current_updated != entry_updated {
                continue;
            }
            arguments.insert("memoryId".to_string(), Value::String(memory_id.to_string()));
            if kind == "update" {
                arguments.insert(
                    "text".to_string(),
                    Value::String(text_of(operation, "text").unwrap_or("").to_string()),
                );
                merge_site(&mut arguments, operation);
            }
        }
        let mut call = Map::new();
        call.insert("index".to_string(), Value::from(index));
        call.insert(
            "tool".to_string(),
            Value::String(if kind == "forget" { "forget_memory" } else { "remember" }.to_string()),
        );
        call.insert("arguments".to_string(), Value::Object(arguments));
        calls.push(Value::Object(call));
    }
    Ok(Value::Array(calls))
}

fn memory_review_saved(input: &Map<String, Value>) -> Result<Value, String> {
    let operations = input
        .get("operations")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut changed: Vec<String> = Vec::new();
    for operation in operations {
        let Some(record) = operation.as_object() else {
            return Err(invalid());
        };
        if text_of(record, "type") != Some("add")
            && let Some(memory_id) = text_of(record, "memoryId")
            && !changed.iter().any(|seen| seen == memory_id)
        {
            changed.push(memory_id.to_string());
        }
    }
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut saved_texts: Vec<Value> = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else {
            return Err(invalid());
        };
        let id = text_of(record, "id").unwrap_or("");
        if changed.iter().any(|seen| seen == id) {
            continue;
        }
        if let Some(text) = record.get("normalizedText") {
            saved_texts.push(text.clone());
        }
    }
    let mut out = Map::new();
    out.insert(
        "changedIds".to_string(),
        Value::Array(changed.into_iter().map(Value::String).collect()),
    );
    out.insert("savedTexts".to_string(), Value::Array(saved_texts));
    Ok(Value::Object(out))
}

fn essential_memory_bytes(input: &Map<String, Value>) -> Result<Value, String> {
    let memories = input
        .get("memories")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut entries: Vec<Value> = Vec::new();
    for memory in memories {
        let Some(record) = memory.as_object() else {
            return Err(invalid());
        };
        let mut entry = Map::new();
        for key in ["id", "text", "origin"] {
            entry.insert(key.to_string(), record.get(key).cloned().unwrap_or(Value::Null));
        }
        if let Some(site) = record.get("site").and_then(Value::as_str)
            && !site.is_empty()
        {
            entry.insert("site".to_string(), Value::String(site.to_string()));
        }
        entries.push(Value::Object(entry));
    }
    let body = serde_json::to_string(&Value::Array(entries)).map_err(|_| invalid())?;
    let count_text = match memories.len() {
        0 => "0".to_string(),
        count => count.to_string(),
    };
    let serialized = format!("<agent_memories count=\"{count_text}\n{body}\n</agent_memories>");
    Ok(Value::from(serialized.len()))
}

fn review_base_entries(input: &Map<String, Value>) -> Result<Value, String> {
    let memory_ids = input
        .get("memoryIds")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let selections = input
        .get("selections")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut entries: Vec<Value> = Vec::new();
    for memory_id in memory_ids {
        let Some(id) = memory_id.as_str() else {
            return Err(invalid());
        };
        let selection = selections.get(id).and_then(Value::as_object);
        let inclusion = selection
            .and_then(|record| record.get("inclusion"))
            .and_then(Value::as_str)
            .unwrap_or("searchable");
        let user_controlled = selection
            .and_then(|record| record.get("userControlled"))
            .and_then(Value::as_bool)
            == Some(true);
        let mut entry = Map::new();
        entry.insert("memoryId".to_string(), Value::String(id.to_string()));
        entry.insert("inclusion".to_string(), Value::String(inclusion.to_string()));
        entry.insert("userControlled".to_string(), Value::Bool(user_controlled));
        entries.push(Value::Object(entry));
    }
    Ok(Value::Array(entries))
}

fn remember_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let fail = |key: &str| {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String("fail".to_string()));
        out.insert("key".to_string(), Value::String(key.to_string()));
        Ok(Value::Object(out))
    };
    if !flag(input, "argsRecord") || !flag(input, "textString") {
        return fail("textRequired");
    }
    let text = text_of(input, "text").unwrap_or("");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return fail("textRequired");
    }
    let text_limit = input.get("textLimit").and_then(Value::as_i64).unwrap_or(0);
    if trimmed.chars().count() as i64 > text_limit {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String("failTooLong".to_string()));
        out.insert("textLength".to_string(), Value::from(trimmed.chars().count()));
        return Ok(Value::Object(out));
    }
    if flag(input, "inclusionInvalid") {
        return fail("inclusionInvalid");
    }
    if flag(input, "siteInvalid") {
        return fail("siteInvalid");
    }
    if flag(input, "memoryIdInvalid") {
        return fail("memoryIdInvalid");
    }
    if flag(input, "memoryIdPresent") && !flag(input, "currentExists") {
        return fail("memoryGone");
    }
    let source_user_controlled = flag(input, "sourceUserControlled");
    let duplicate_user_controlled = flag(input, "duplicateUserControlled");
    let selection_user_controlled = duplicate_user_controlled || source_user_controlled;
    let inclusion_present = flag(input, "inclusionPresent");
    let inclusion_differs = flag(input, "inclusionDiffersFromSelection");
    if flag(input, "duplicateExists") && source_user_controlled {
        return fail("userControlled");
    }
    if selection_user_controlled && inclusion_present && inclusion_differs {
        return fail("userControlled");
    }
    if !flag(input, "memoryIdPresent") && flag(input, "duplicateExists") && selection_user_controlled {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String("unchanged".to_string()));
        out.insert(
            "memoryId".to_string(),
            Value::String(text_of(input, "duplicateId").unwrap_or("").to_string()),
        );
        out.insert(
            "inclusion".to_string(),
            Value::String(text_of(input, "selectionInclusion").unwrap_or("").to_string()),
        );
        return Ok(Value::Object(out));
    }
    let intended = if inclusion_present {
        text_of(input, "inclusion").unwrap_or("searchable").to_string()
    } else if selection_user_controlled {
        text_of(input, "selectionInclusion").unwrap_or("searchable").to_string()
    } else if flag(input, "selectedInEssentials") {
        "essential".to_string()
    } else {
        "searchable".to_string()
    };
    let mut inclusion = intended.clone();
    let mut downgraded = false;
    if inclusion == "essential" && flag(input, "essentialOverBudget") {
        if flag(input, "memoryIdPresent") && flag(input, "sourceInclusionEssential") {
            return fail("essentialBudget");
        }
        inclusion = "searchable".to_string();
        downgraded = true;
    }
    if !flag(input, "memoryIdPresent") {
        let saved = input.get("projectedSize").and_then(Value::as_i64).unwrap_or(0);
        let limit = input.get("memoryLimit").and_then(Value::as_i64).unwrap_or(0);
        if saved >= limit && !flag(input, "projectedHasText") {
            let mut out = Map::new();
            out.insert("action".to_string(), Value::String("failLimit".to_string()));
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
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String("stage".to_string()));
    out.insert("inclusion".to_string(), Value::String(inclusion));
    out.insert("intendedInclusion".to_string(), Value::String(intended));
    out.insert("downgraded".to_string(), Value::Bool(downgraded));
    Ok(Value::Object(out))
}

fn forget_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let action = if !flag(input, "argsValid") {
        "memoryIdRequired"
    } else if !flag(input, "currentExists") {
        "memoryGone"
    } else if flag(input, "selectionUserControlled") {
        "userControlled"
    } else {
        "stage"
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn revision_chain(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut chain: Vec<(i64, i64)> = Vec::new();
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let Some(from) = pair[0].as_i64() else {
            return Err(invalid());
        };
        let Some(to) = pair[1].as_i64() else {
            return Err(invalid());
        };
        chain.push((from, to));
    }
    let mut next = input.get("revision").and_then(Value::as_i64).ok_or_else(invalid)?;
    let mut guard = 0usize;
    while let Some((_, to)) = chain.iter().find(|(from, _)| *from == next) {
        next = *to;
        guard += 1;
        if guard > chain.len() + 1 {
            break;
        }
    }
    Ok(Value::from(next))
}

fn staged_result_status(input: &Map<String, Value>) -> Result<Value, String> {
    let status = if flag(input, "turnRunning") {
        "staged"
    } else if flag(input, "beforeEqualsAfter") {
        "unchanged"
    } else {
        text_of(input, "appliedKind").unwrap_or("")
    };
    Ok(Value::String(status.to_string()))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
"memoryStagedResultAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(staged_result_status(input)?)
        }
        "memoryRevisionChainAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(revision_chain(input)?)
        }
        "memoryRememberAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(remember_decision(input)?)
        }
        "memoryForgetAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(forget_decision(input)?)
        }
        "memoryReviewBaseEntriesAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(review_base_entries(input)?)
        }
        "essentialMemoryBytesAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(essential_memory_bytes(input)?)
        }
        "memoryReviewSavedAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(memory_review_saved(input)?)
        }
        "memoryReviewPlanAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(memory_review_plan(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_memory_review_plan_v1(request: *const c_char) -> *mut c_char {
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
    fn essential_memory_bytes_handles_utf8() {
        let res = run(json!({
            "op": "essentialMemoryBytesAll",
            "input": { "memories": [{ "text": "Memoria en español", "essential": true }] }
        }))
        .unwrap();
        assert!(res["value"].as_u64().is_some());
    }
}
