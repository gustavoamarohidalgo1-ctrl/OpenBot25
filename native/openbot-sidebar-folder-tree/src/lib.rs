use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn parent_entries(request: &Value) -> Result<Vec<(String, String)>, String> {
    let raw = match request.get("parents") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        out.push((string_field(item, "child")?, string_field(item, "parent")?));
    }
    Ok(out)
}

fn parent_of<'a>(parents: &'a [(String, String)], id: &str) -> Option<&'a str> {
    parents
        .iter()
        .rev()
        .find(|(child, _)| child == id)
        .map(|(_, parent)| parent.as_str())
}

fn ancestors_of(parents: &[(String, String)], section_id: &str) -> Vec<String> {
    let mut chain: Vec<String> = Vec::new();
    let mut current = parent_of(parents, section_id).map(|s| s.to_string());
    while let Some(parent_id) = current {
        if chain.contains(&parent_id) {
            break;
        }
        chain.insert(0, parent_id.clone());
        current = parent_of(parents, &parent_id).map(|s| s.to_string());
    }
    chain
}

fn height_of(parents: &[(String, String)], section_id: &str, seen: &mut Vec<String>) -> usize {
    let mut height = 0usize;
    for (child, parent) in parents {
        if parent == section_id && !seen.contains(child) {
            seen.push(child.clone());
            height = height.max(1 + height_of(parents, child, seen));
        }
    }
    height
}

fn ancestors(request: &Value) -> Result<Value, String> {
    let parents = parent_entries(request)?;
    let section_id = string_field(request, "sectionId")?;
    let chain = ancestors_of(&parents, &section_id);
    let mut result = Map::new();
    result.insert(
        "chain".to_string(),
        Value::Array(chain.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn height(request: &Value) -> Result<Value, String> {
    let parents = parent_entries(request)?;
    let section_id = string_field(request, "sectionId")?;
    let mut seen: Vec<String> = vec![section_id.clone()];
    let value = height_of(&parents, &section_id, &mut seen);
    let mut result = Map::new();
    result.insert("height".to_string(), Value::from(value as u64));
    Ok(Value::Object(result))
}

fn tree_order(request: &Value) -> Result<Value, String> {
    let parents = parent_entries(request)?;
    let order_raw = match request.get("order") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut order: Vec<String> = Vec::with_capacity(order_raw.len());
    for item in order_raw {
        match item {
            Value::String(text) => order.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    let present: Vec<String> = order.clone();
    let mut children: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for section_id in &order {
        let parent = parent_of(&parents, section_id).map(|s| s.to_string());
        let key = match parent {
            Some(parent_id) if present.contains(&parent_id) => Some(parent_id),
            _ => None,
        };
        match children.iter_mut().find(|(existing, _)| existing == &key) {
            Some((_, list)) => list.push(section_id.clone()),
            None => children.push((key, vec![section_id.clone()])),
        }
    }
    let mut result: Vec<String> = Vec::new();
    fn visit(
        id: &str,
        children: &[(Option<String>, Vec<String>)],
        result: &mut Vec<String>,
    ) {
        if result.iter().any(|existing| existing == id) {
            return;
        }
        result.push(id.to_string());
        if let Some((_, list)) = children.iter().find(|(key, _)| key.as_deref() == Some(id)) {
            for child in list.clone() {
                visit(&child, children, result);
            }
        }
    }
    if let Some((_, roots)) = children.iter().find(|(key, _)| key.is_none()) {
        for root in roots.clone() {
            visit(&root, &children, &mut result);
        }
    }
    for section_id in &order {
        visit(section_id, &children, &mut result);
    }
    let mut out = Map::new();
    out.insert(
        "order".to_string(),
        Value::Array(result.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(out))
}

fn folder_path(request: &Value) -> Result<Value, String> {
    let parents = parent_entries(request)?;
    let section_id = string_field(request, "sectionId")?;
    let names_raw = match request.get("names") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut names: Vec<(String, String)> = Vec::with_capacity(names_raw.len());
    for item in names_raw {
        names.push((string_field(item, "id")?, string_field(item, "name")?));
    }
    let mut chain = ancestors_of(&parents, &section_id);
    chain.push(section_id);
    let mut path: Vec<Value> = Vec::new();
    for id in &chain {
        if let Some((_, name)) = names.iter().rev().find(|(name_id, _)| name_id == id) {
            path.push(Value::String(name.clone()));
        }
    }
    let mut result = Map::new();
    result.insert("path".to_string(), Value::Array(path));
    Ok(Value::Object(result))
}

fn la_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn la_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    match record.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn la_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn la_error(marker: &str) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("error".to_string(), Value::String(marker.to_string()));
    Ok(Value::Object(out))
}

fn la_snapshot(
    revision: i64,
    sections: Vec<Value>,
    order: Vec<String>,
    assignments: Map<String, Value>,
    agent_order: Vec<String>,
) -> Value {
    serde_json::json!({
        "revision": revision,
        "sections": sections,
        "order": order,
        "agentAssignments": Value::Object(assignments),
        "agentOrder": agent_order,
    })
}

fn la_finish(snapshot: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("snapshot".to_string(), snapshot);
    Ok(Value::Object(out))
}

fn la_section_id(section: &Value) -> String {
    section.get("id").and_then(Value::as_str).unwrap_or("").to_string()
}

fn la_section_parent(section: &Value) -> Option<String> {
    section.get("parentId").and_then(Value::as_str).map(|text| text.to_string())
}

fn la_set_parent(parents: &mut Vec<(String, String)>, child: &str, parent: &str) {
    if let Some(entry) = parents.iter_mut().find(|(known, _)| known == child) {
        entry.1 = parent.to_string();
    } else {
        parents.push((child.to_string(), parent.to_string()));
    }
}

fn la_tree_order(order: &[String], parents: &[(String, String)]) -> Vec<String> {
    let present: Vec<String> = order.to_vec();
    let mut children: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for section_id in order {
        let parent = parent_of(parents, section_id).map(|text| text.to_string());
        let key = match parent {
            Some(parent_id) if present.contains(&parent_id) => Some(parent_id),
            _ => None,
        };
        match children.iter_mut().find(|(existing, _)| existing == &key) {
            Some((_, list)) => list.push(section_id.clone()),
            None => children.push((key, vec![section_id.clone()])),
        }
    }
    let mut result: Vec<String> = Vec::new();
    fn visit(id: &str, children: &[(Option<String>, Vec<String>)], result: &mut Vec<String>) {
        if result.iter().any(|existing| existing == id) {
            return;
        }
        result.push(id.to_string());
        if let Some((_, list)) = children.iter().find(|(key, _)| key.as_deref() == Some(id)) {
            for child in list.clone() {
                visit(&child, children, result);
            }
        }
    }
    if let Some((_, roots)) = children.iter().find(|(key, _)| key.is_none()) {
        for root in roots.clone() {
            visit(&root, &children, &mut result);
        }
    }
    for section_id in order {
        visit(section_id, &children, &mut result);
    }
    result
}

fn la_parents(sections: &[Value], order: &[String], levels: i64) -> Vec<(String, String)> {
    let known: Vec<String> = sections.iter().map(la_section_id).collect();
    let rank_of = |id: &str| -> usize {
        order
            .iter()
            .position(|candidate| candidate == id)
            .unwrap_or(usize::MAX)
    };
    let mut ordered: Vec<usize> = (0..sections.len()).collect();
    ordered.sort_by_key(|index| rank_of(&la_section_id(&sections[*index])));
    let mut parents: Vec<(String, String)> = Vec::new();
    for index in ordered {
        let section = &sections[index];
        let id = la_section_id(section);
        let Some(parent_id) = la_section_parent(section) else {
            continue;
        };
        if parent_id == id || !known.contains(&parent_id) {
            continue;
        }
        let mut ancestor = Some(parent_id.clone());
        while let Some(current) = ancestor.clone() {
            if current == id {
                break;
            }
            ancestor = parent_of(&parents, &current).map(|text| text.to_string());
        }
        if ancestor.is_none() {
            la_set_parent(&mut parents, &id, &parent_id);
        }
    }
    if levels >= 2 {
        let tree_order = la_tree_order(order, &parents);
        let level_count = levels as usize;
        for section_id in &tree_order {
            let chain = ancestors_of(&parents, section_id);
            if chain.len() >= level_count {
                let parent_id = chain[level_count - 2].clone();
                la_set_parent(&mut parents, section_id, &parent_id);
            }
        }
    }
    parents
}

fn la_with_parent(section: &Value, parent: Option<&str>) -> Value {
    let id = la_section_id(section);
    let name = section.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    match parent {
        Some(parent_id) => serde_json::json!({ "id": id, "name": name, "parentId": parent_id }),
        None => serde_json::json!({ "id": id, "name": name }),
    }
}

fn la_valid_name(
    raw: &str,
    sections: &[Value],
    except_id: Option<&str>,
    name_limit: i64,
) -> Result<String, String> {
    let trimmed = la_trim(raw);
    if trimmed.is_empty() {
        return Err("sectionNameRequired".to_string());
    }
    if js_length(trimmed) as i64 > name_limit {
        return Err("sectionNameTooLong".to_string());
    }
    let lowered = trimmed.to_lowercase();
    for section in sections {
        if Some(la_section_id(section).as_str()) == except_id {
            continue;
        }
        let existing = section.get("name").and_then(Value::as_str).unwrap_or("");
        if existing.to_lowercase() == lowered {
            return Err("sectionNameDuplicate".to_string());
        }
    }
    Ok(trimmed.to_string())
}

fn la_require(sections: &[Value], id: &str) -> Result<(), String> {
    if sections.iter().any(|section| la_section_id(section) == id) {
        Ok(())
    } else {
        Err("plain:Unknown sidebar section.".to_string())
    }
}

fn la_string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn apply_layout_action(request: &Value) -> Result<Value, String> {
    let snapshot = request.get("snapshot").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let action = request.get("action").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let revision = snapshot.get("revision").and_then(Value::as_i64).unwrap_or(0);
    let sections: Vec<Value> = snapshot
        .get("sections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let order = la_string_list(snapshot.get("order"));
    let assignments: Map<String, Value> = snapshot
        .get("agentAssignments")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let agent_order = la_string_list(snapshot.get("agentOrder"));
    let agent_ids = la_string_list(request.get("agentIds"));
    let request_map = request.as_object().ok_or_else(invalid)?;
    let new_id = la_text(request_map, "newId");
    let section_limit = request.get("sectionLimit").and_then(Value::as_i64).unwrap_or(0);
    let name_limit = request.get("nameLimit").and_then(Value::as_i64).unwrap_or(0);
    let levels = request.get("levels").and_then(Value::as_i64).unwrap_or(0);
    let people_id = la_text(request_map, "peopleId");
    let unassigned_id = la_text(request_map, "unassignedId");
    let current = || la_snapshot(revision, sections.clone(), order.clone(), assignments.clone(), agent_order.clone());
    let fail = |marker: String| -> Result<Value, String> { la_error(&marker) };
    match la_text(&action, "type").as_str() {
        "create" => {
            if sections.len() as i64 >= section_limit {
                return fail("sectionLimit".to_string());
            }
            let name = match la_valid_name(&la_text(&action, "name"), &sections, None, name_limit) {
                Ok(name) => name,
                Err(marker) => return fail(marker),
            };
            let agent_id = la_opt_text(&action, "agentId");
            if let Some(agent) = &agent_id {
                if !agent_ids.contains(agent) {
                    return fail("plain:Unknown agent.".to_string());
                }
            }
            let parent_id = la_opt_text(&action, "parentId");
            if let Some(parent) = &parent_id {
                if let Err(marker) = la_require(&sections, parent) {
                    return fail(marker);
                }
                let parents = la_parents(&sections, &order, levels);
                if ancestors_of(&parents, parent).len() as i64 + 1 >= levels {
                    return fail("sidebarFolderTooDeep".to_string());
                }
            }
            let mut new_sections = sections.clone();
            new_sections.push(la_with_parent(&serde_json::json!({ "id": new_id, "name": name }), parent_id.as_deref()));
            let mut new_order = order.clone();
            new_order.push(new_id.clone());
            let mut new_assignments = assignments.clone();
            if let Some(agent) = &agent_id {
                new_assignments.insert(agent.clone(), Value::String(new_id.clone()));
            }
            la_finish(la_snapshot(revision + 1, new_sections, new_order, new_assignments, agent_order.clone()))
        }
        "rename" => {
            let section_id = la_text(&action, "sectionId");
            if let Err(marker) = la_require(&sections, &section_id) {
                return fail(marker);
            }
            let name = match la_valid_name(&la_text(&action, "name"), &sections, Some(&section_id), name_limit) {
                Ok(name) => name,
                Err(marker) => return fail(marker),
            };
            let old_name = sections
                .iter()
                .find(|section| la_section_id(section) == section_id)
                .and_then(|section| section.get("name").cloned())
                .unwrap_or(Value::Null);
            if Value::String(name.clone()) == old_name {
                return la_finish(current());
            }
            let new_sections: Vec<Value> = sections
                .iter()
                .map(|section| {
                    if la_section_id(section) == section_id {
                        let mut changed = section.clone();
                        if let Some(record) = changed.as_object_mut() {
                            record.insert("name".to_string(), Value::String(name.clone()));
                        }
                        changed
                    } else {
                        section.clone()
                    }
                })
                .collect();
            la_finish(la_snapshot(revision + 1, new_sections, order.clone(), assignments.clone(), agent_order.clone()))
        }
        "delete" => {
            let section_id = la_text(&action, "sectionId");
            if let Err(marker) = la_require(&sections, &section_id) {
                return fail(marker);
            }
            let parents = la_parents(&sections, &order, levels);
            let parent_id = parent_of(&parents, &section_id).map(|text| text.to_string());
            let new_sections: Vec<Value> = sections
                .iter()
                .filter(|section| la_section_id(section) != section_id)
                .map(|section| {
                    if la_section_parent(section).as_deref() == Some(section_id.as_str()) {
                        la_with_parent(section, parent_id.as_deref())
                    } else {
                        section.clone()
                    }
                })
                .collect();
            let new_order: Vec<String> = order.iter().filter(|id| **id != section_id).cloned().collect();
            let mut new_assignments = Map::new();
            for (agent, assigned) in &assignments {
                if assigned.as_str() == Some(section_id.as_str()) {
                    if let Some(parent) = &parent_id {
                        new_assignments.insert(agent.clone(), Value::String(parent.clone()));
                    }
                } else {
                    new_assignments.insert(agent.clone(), assigned.clone());
                }
            }
            la_finish(la_snapshot(revision + 1, new_sections, new_order, new_assignments, agent_order.clone()))
        }
        "nest" => {
            let section_id = la_text(&action, "sectionId");
            let parent_id = la_opt_text(&action, "parentId");
            if section_id == people_id || section_id == unassigned_id {
                if parent_id.is_some() {
                    return fail("sidebarFolderMoveInvalid".to_string());
                }
            } else if let Err(marker) = la_require(&sections, &section_id) {
                return fail(marker);
            }
            let parents = la_parents(&sections, &order, levels);
            if let Some(parent) = &parent_id {
                if let Err(marker) = la_require(&sections, parent) {
                    return fail(marker);
                }
                if parent == &section_id || ancestors_of(&parents, parent).contains(&section_id) {
                    return fail("sidebarFolderMoveInvalid".to_string());
                }
            }
            let depth = parent_id.as_ref().map_or(0, |parent| ancestors_of(&parents, parent).len() as i64 + 1);
            if depth + height_of(&parents, &section_id, &mut Vec::new()) as i64 >= levels {
                return fail("sidebarFolderTooDeep".to_string());
            }
            let before_id = la_opt_text(&action, "beforeSectionId");
            if let Some(before) = &before_id {
                if before == &section_id || !order.contains(before) {
                    return fail("plain:Unknown sidebar section order target.".to_string());
                }
                if parent_of(&parents, before) != parent_id.as_deref() {
                    return fail("sidebarFolderMoveInvalid".to_string());
                }
            }
            let mut new_order: Vec<String> = order.iter().filter(|id| **id != section_id).cloned().collect();
            let insertion = match &before_id {
                Some(before) => new_order.iter().position(|id| id == before).unwrap_or(new_order.len()),
                None => new_order.len(),
            };
            new_order.insert(insertion, section_id.clone());
            let moved_sections: Vec<Value> = sections
                .iter()
                .map(|section| {
                    if la_section_id(section) == section_id {
                        la_with_parent(section, parent_id.as_deref())
                    } else {
                        section.clone()
                    }
                })
                .collect();
            let tree_parents = la_parents(&moved_sections, &new_order, levels);
            let tree_sections: Vec<Value> = moved_sections
                .iter()
                .map(|section| la_with_parent(section, parent_of(&tree_parents, &la_section_id(section))))
                .collect();
            let tree_order = la_tree_order(&new_order, &tree_parents);
            if tree_order == order && parent_of(&parents, &section_id) == parent_id.as_deref() {
                return la_finish(current());
            }
            la_finish(la_snapshot(revision + 1, tree_sections, tree_order, assignments.clone(), agent_order.clone()))
        }
        "move" => {
            let section_id = la_text(&action, "sectionId");
            let Some(index) = order.iter().position(|id| *id == section_id) else {
                return fail("plain:Unknown sidebar section.".to_string());
            };
            let step = if la_text(&action, "direction") == "up" { -1 } else { 1 };
            let steps = action.get("steps").and_then(Value::as_i64).unwrap_or(1);
            let target = index as i64 + step * steps;
            if target < 0 || target >= order.len() as i64 {
                return la_finish(current());
            }
            let mut new_order = order.clone();
            let moved = new_order.remove(index);
            new_order.insert(target as usize, moved);
            la_finish(la_snapshot(revision + 1, sections.clone(), new_order, assignments.clone(), agent_order.clone()))
        }
        "assign" => {
            let agent_id = la_text(&action, "agentId");
            if !agent_ids.contains(&agent_id) {
                return fail("plain:Unknown agent.".to_string());
            }
            let section_id = la_opt_text(&action, "sectionId");
            if let Some(section) = &section_id {
                if let Err(marker) = la_require(&sections, section) {
                    return fail(marker);
                }
            }
            let mut new_assignments = assignments.clone();
            match &section_id {
                Some(section) => {
                    new_assignments.insert(agent_id.clone(), Value::String(section.clone()));
                }
                None => {
                    new_assignments.remove(&agent_id);
                }
            }
            if new_assignments.get(&agent_id) == assignments.get(&agent_id) {
                return la_finish(current());
            }
            la_finish(la_snapshot(revision + 1, sections.clone(), order.clone(), new_assignments, agent_order.clone()))
        }
        "move-agent" => {
            let agent_id = la_text(&action, "agentId");
            if !agent_ids.contains(&agent_id) {
                return fail("plain:Unknown agent.".to_string());
            }
            let section_id = la_opt_text(&action, "sectionId");
            if let Some(section) = &section_id {
                if let Err(marker) = la_require(&sections, section) {
                    return fail(marker);
                }
            }
            let before_id = la_opt_text(&action, "beforeAgentId");
            if let Some(before) = &before_id {
                if !agent_ids.contains(before) || before == &agent_id {
                    return fail("plain:Unknown agent order target.".to_string());
                }
                if assignments.get(before).and_then(Value::as_str) != section_id.as_deref() {
                    return fail("plain:Agent order target belongs to another section.".to_string());
                }
            }
            let mut normalized: Vec<String> = Vec::new();
            for candidate in agent_order.iter().chain(agent_ids.iter()) {
                if agent_ids.contains(candidate) && !normalized.contains(candidate) {
                    normalized.push(candidate.clone());
                }
            }
            let mut new_agent_order: Vec<String> = normalized.iter().filter(|id| **id != agent_id).cloned().collect();
            let insertion = match &before_id {
                Some(before) => new_agent_order.iter().position(|id| id == before).unwrap_or(new_agent_order.len()),
                None => {
                    let mut found = new_agent_order.len();
                    for (index, candidate) in new_agent_order.iter().enumerate() {
                        if assignments.get(candidate).and_then(Value::as_str) == section_id.as_deref() {
                            found = index + 1;
                        }
                    }
                    found
                }
            };
            new_agent_order.insert(insertion, agent_id.clone());
            let mut new_assignments = assignments.clone();
            match &section_id {
                Some(section) => {
                    new_assignments.insert(agent_id.clone(), Value::String(section.clone()));
                }
                None => {
                    new_assignments.remove(&agent_id);
                }
            }
            if new_agent_order == agent_order && new_assignments.get(&agent_id) == assignments.get(&agent_id) {
                return la_finish(current());
            }
            la_finish(la_snapshot(revision + 1, sections.clone(), order.clone(), new_assignments, new_agent_order))
        }
        _ => Err(invalid()),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "ancestors" => ancestors(&request),
        "height" => height(&request),
        "treeOrder" => tree_order(&request),
        "folderPath" => folder_path(&request),
        "applyLayoutAction" => apply_layout_action(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_sidebar_folder_tree_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_sidebar_folder_tree_next(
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
