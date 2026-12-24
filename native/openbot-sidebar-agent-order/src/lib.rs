use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_array(parent: &Value, name: &str) -> Result<Vec<String>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn verdicts(parent: &Value, name: &str) -> Result<Vec<Option<bool>>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::Bool(value) => out.push(Some(*value)),
            Value::Null => out.push(None),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn normalized_order(request: &Value) -> Result<Value, String> {
    let stored = string_array(request, "stored")?;
    let living_ids = string_array(request, "livingIds")?;
    let living = verdicts(request, "living")?;
    if living.len() != stored.len() + living_ids.len() {
        return Err(invalid());
    }
    let mut seen: Vec<String> = Vec::new();
    let mut order: Vec<Value> = Vec::new();
    let mut needs: Vec<Value> = Vec::new();
    let mut cursor = 0usize;
    for id in stored.iter().chain(living_ids.iter()) {
        let verdict = living[cursor];
        cursor += 1;
        match verdict {
            Some(true) => {
                if !seen.contains(id) {
                    seen.push(id.clone());
                    order.push(Value::String(id.clone()));
                }
            }
            Some(false) => {}
            None => needs.push(Value::from((cursor - 1) as u64)),
        }
    }
    let mut result = Map::new();
    result.insert("order".to_string(), Value::Array(order));
    result.insert("needs".to_string(), Value::Array(needs));
    Ok(Value::Object(result))
}

fn arrays_equal(request: &Value) -> Result<Value, String> {
    let left = string_array(request, "left")?;
    let right = string_array(request, "right")?;
    let mut result = Map::new();
    result.insert("equal".to_string(), Value::Bool(left == right));
    Ok(Value::Object(result))
}

fn sb_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn sb_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn sb_pairs(value: Option<&Value>) -> Vec<(String, Value)> {
    match value.and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(|item| {
                let pair = item.as_array()?;
                let key = pair.first()?.as_str()?.to_string();
                Some((key, pair.get(1).cloned().unwrap_or(Value::Null)))
            })
            .collect(),
        None => Vec::new(),
    }
}

fn sb_parent_of(parents: &[(String, Value)], id: &str) -> Option<String> {
    parents
        .iter()
        .find(|(known, _)| known == id)
        .and_then(|(_, value)| value.as_str().map(|text| text.to_string()))
}

fn sb_with_folder_tree(layout: &Map<String, Value>, parents: &[(String, Value)], tree_order: &[Value]) -> Map<String, Value> {
    let mut out = layout.clone();
    let sections = layout.get("sections").and_then(Value::as_array).cloned().unwrap_or_default();
    let mapped: Vec<Value> = sections
        .iter()
        .filter_map(Value::as_object)
        .map(|section| {
            let id = sb_text(section, "id");
            let mut entry = Map::new();
            entry.insert("id".to_string(), Value::String(id.clone()));
            entry.insert("name".to_string(), section.get("name").cloned().unwrap_or(Value::Null));
            if let Some(parent) = sb_parent_of(parents, &id) {
                entry.insert("parentId".to_string(), Value::String(parent));
            }
            Value::Object(entry)
        })
        .collect();
    out.insert("sections".to_string(), Value::Array(mapped));
    out.insert("order".to_string(), Value::Array(tree_order.to_vec()));
    out
}

fn sb_op_with_folder_tree(request: &Value) -> Result<Value, String> {
    let layout = request.get("layout").and_then(Value::as_object).cloned().unwrap_or_default();
    let parents = sb_pairs(request.get("parents"));
    let tree_order = request
        .get("treeOrder")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    sb_string_result(Value::Object(sb_with_folder_tree(&layout, &parents, &tree_order)).to_string())
}

fn sb_op_valid_section_name(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let name = sb_text(&record, "name");
    let trimmed = js_trim(&name);
    let limit = record.get("nameLimit").and_then(Value::as_i64).unwrap_or(40);
    if trimmed.is_empty() {
        return sb_string_result("required".to_string());
    }
    if js_length(trimmed) as i64 > limit {
        return sb_string_result("tooLong".to_string());
    }
    let existing: Vec<String> = match record.get("existingNames") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    if existing.iter().any(|known| known.to_lowercase() == trimmed.to_lowercase()) {
        return sb_string_result("duplicate".to_string());
    }
    sb_string_result(format!("ok:{}", trimmed))
}

fn sb_op_with_parent(request: &Value) -> Result<Value, String> {
    let section = request.get("section").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_string(), section.get("id").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), section.get("name").cloned().unwrap_or(Value::Null));
    if let Some(parent) = request.get("parentId").and_then(Value::as_str) {
        out.insert("parentId".to_string(), Value::String(parent.to_string()));
    }
    sb_string_result(Value::Object(out).to_string())
}

fn sb_op_require_custom_section(request: &Value) -> Result<Value, String> {
    let layout = request.get("layout").and_then(Value::as_object).cloned().unwrap_or_default();
    let section_id = request.get("sectionId").and_then(Value::as_str).unwrap_or("").to_string();
    let found = layout
        .get("sections")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|entry| entry.as_object().and_then(|record| record.get("id")).and_then(Value::as_str) == Some(section_id.as_str()))
                .cloned()
        });
    match found {
        Some(section) => sb_string_result(section.to_string()),
        None => sb_string_result("null".to_string()),
    }
}

fn sb_is_uuid_v4(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let dash = |index: usize| bytes.get(index) == Some(&b'-');
    dash(8) && dash(13) && dash(18) && dash(23)
        && bytes.get(14) == Some(&b'4')
        && matches!(bytes.get(19), Some(b'8' | b'9' | b'a' | b'b' | b'A' | b'B'))
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 8 | 13 | 18 | 23) || byte.is_ascii_hexdigit())
}

fn sb_complete_order(order: &[Value], ids: &[String]) -> bool {
    let mut expected: Vec<String> = vec!["people".to_string(), "unassigned".to_string()];
    expected.extend(ids.iter().cloned());
    if order.len() != expected.len() {
        return false;
    }
    let mut seen: Vec<String> = Vec::new();
    order.iter().all(|entry| {
        let Some(text) = entry.as_str() else {
            return false;
        };
        if seen.contains(&text.to_string()) {
            return false;
        }
        seen.push(text.to_string());
        expected.contains(&text.to_string())
    })
}

fn sb_body_valid(value: &Value, section_limit: i64, name_limit: i64, identifier_limit: i64) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let revision = record.get("revision").and_then(Value::as_f64);
    match revision {
        Some(number) if number.is_finite() && number.fract() == 0.0 && number >= 0.0 => {}
        _ => return false,
    }
    let Some(sections) = record.get("sections").and_then(Value::as_array) else {
        return false;
    };
    if (sections.len() as i64) > section_limit {
        return false;
    }
    let Some(order) = record.get("order").and_then(Value::as_array) else {
        return false;
    };
    let Some(assignments) = record.get("agentAssignments").and_then(Value::as_object) else {
        return false;
    };
    let mut ids: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for candidate in sections {
        let Some(section) = candidate.as_object() else {
            return false;
        };
        let (Some(id), Some(name)) = (section.get("id").and_then(Value::as_str), section.get("name").and_then(Value::as_str)) else {
            return false;
        };
        if !sb_is_uuid_v4(id) || js_trim(name) != name || name.is_empty() {
            return false;
        }
        if js_length(name) as i64 > name_limit {
            return false;
        }
        let normalized = name.to_lowercase();
        if ids.contains(&id.to_string()) || names.contains(&normalized) {
            return false;
        }
        ids.push(id.to_string());
        names.push(normalized);
    }
    if !sb_complete_order(order, &ids) {
        return false;
    }
    assignments.iter().all(|(agent_id, section_id)| {
        !agent_id.is_empty()
            && js_length(agent_id) as i64 <= identifier_limit
            && section_id.as_str().map_or(false, |text| ids.iter().any(|known| known == text))
    })
}

fn sb_limits(request: &Value) -> (i64, i64, i64) {
    (
        request.get("sectionLimit").and_then(Value::as_i64).unwrap_or(100),
        request.get("nameLimit").and_then(Value::as_i64).unwrap_or(40),
        request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128),
    )
}

fn sb_op_is_stored_body(request: &Value) -> Result<Value, String> {
    let (section_limit, name_limit, identifier_limit) = sb_limits(request);
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = sb_body_valid(&value, section_limit, name_limit, identifier_limit);
    sb_string_result(if ok { "true".to_string() } else { "false".to_string() })
}

fn sb_op_is_stored_layout(request: &Value) -> Result<Value, String> {
    let (section_limit, name_limit, identifier_limit) = sb_limits(request);
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = match value.as_object() {
        Some(record) => {
            let revision_ok = record.get("revision").map_or(false, Value::is_number);
            let agent_order_ok = match record.get("agentOrder").and_then(Value::as_array) {
                Some(items) => {
                    let mut seen: Vec<String> = Vec::new();
                    items.iter().all(|entry| {
                        entry.as_str().map_or(false, |text| {
                            !text.is_empty()
                                && js_length(text) as i64 <= identifier_limit
                                && !seen.contains(&text.to_string())
                                && {
                                    seen.push(text.to_string());
                                    true
                                }
                        })
                    })
                }
                None => false,
            };
            record.get("version").and_then(Value::as_i64) == Some(2)
                && revision_ok
                && sb_body_valid(&value, section_limit, name_limit, identifier_limit)
                && agent_order_ok
        }
        None => false,
    };
    sb_string_result(if ok { "true".to_string() } else { "false".to_string() })
}

fn sb_op_is_legacy_layout(request: &Value) -> Result<Value, String> {
    let (section_limit, name_limit, identifier_limit) = sb_limits(request);
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = value.as_object().map_or(false, |record| {
        record.get("version").and_then(Value::as_i64) == Some(1)
            && sb_body_valid(&value, section_limit, name_limit, identifier_limit)
    });
    sb_string_result(if ok { "true".to_string() } else { "false".to_string() })
}

fn sb_op_snapshot_from_stored(request: &Value) -> Result<Value, String> {
    let stored = request.get("stored").and_then(Value::as_object).cloned().unwrap_or_default();
    let parents = sb_pairs(request.get("parents"));
    let tree_order = request.get("treeOrder").and_then(Value::as_array).cloned().unwrap_or_default();
    let has_agent_order = stored.contains_key("agentOrder");
    let mut base = Map::new();
    base.insert("revision".to_string(), stored.get("revision").cloned().unwrap_or(Value::Null));
    base.insert("sections".to_string(), stored.get("sections").cloned().unwrap_or(Value::Null));
    base.insert("order".to_string(), stored.get("order").cloned().unwrap_or(Value::Null));
    base.insert(
        "agentAssignments".to_string(),
        stored.get("agentAssignments").cloned().unwrap_or(Value::Null),
    );
    let mut out = sb_with_folder_tree(&base, &parents, &tree_order);
    if has_agent_order {
        out.insert(
            "agentOrder".to_string(),
            stored.get("agentOrder").cloned().unwrap_or(Value::Null),
        );
    }
    sb_string_result(Value::Object(out).to_string())
}

fn sb_op_stored_section(request: &Value) -> Result<Value, String> {
    let section = request.get("section").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_string(), section.get("id").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), section.get("name").cloned().unwrap_or(Value::Null));
    if let Some(parent) = section.get("parentId").and_then(Value::as_str) {
        out.insert("parentId".to_string(), Value::String(parent.to_string()));
    }
    sb_string_result(Value::Object(out).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "withFolderTree" => sb_op_with_folder_tree(&request),
        "validSectionName" => sb_op_valid_section_name(&request),
        "withParent" => sb_op_with_parent(&request),
        "requireCustomSection" => sb_op_require_custom_section(&request),
        "isStoredSidebarLayoutBody" => sb_op_is_stored_body(&request),
        "isStoredSidebarLayout" => sb_op_is_stored_layout(&request),
        "isLegacyStoredSidebarLayout" => sb_op_is_legacy_layout(&request),
        "snapshotFromStored" => sb_op_snapshot_from_stored(&request),
        "storedSection" => sb_op_stored_section(&request),
        "normalizedOrder" => normalized_order(&request),
        "arraysEqual" => arrays_equal(&request),
        "sidebarToolKind" => {
            let tool = request.get("tool").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let kind = match tool {
                "list_sections" => Some("list"),
                "create_section" => Some("create"),
                "rename_section" => Some("rename"),
                "delete_section" => Some("delete"),
                "assign_agent_section" => Some("assign"),
                _ => None,
            };
            let mut out = Map::new();
            out.insert(
                "kind".to_string(),
                kind.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            Ok(Value::Object(out))
        }
        "targetSectionId" => {
            let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
            let value = if matches!(kind, "rename" | "delete" | "assign") {
                request.get("sectionId").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let mut out = Map::new();
            out.insert("value".to_string(), value);
            Ok(Value::Object(out))
        }
        "knownTarget" => {
            let known = request.get("knownAgent").and_then(Value::as_bool).unwrap_or(false)
                || request.get("knownChannel").and_then(Value::as_bool).unwrap_or(false);
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Bool(known));
            Ok(Value::Object(out))
        }
        "unknownSectionMessage" => {
            let section_id = request
                .get("sectionId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                Value::String(format!(
                    "Unknown sidebar section \"{section_id}\". Use a sectionId from openbot.list_sections, not a section name."
                )),
            );
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_sidebar_agent_order_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_sidebar_agent_order_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
