use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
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

fn gone_folder_ids(request: &Value) -> Result<Value, String> {
    let agent_id = string_field(request, "agentId")?;
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut ids: Vec<Value> = Vec::new();
    for item in entries {
        if string_field(item, "agentId")? == agent_id {
            ids.push(Value::String(string_field(item, "id")?));
        }
    }
    let mut result = Map::new();
    result.insert("ids".to_string(), Value::Array(ids));
    Ok(Value::Object(result))
}

fn kept_placements(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let gone = match request.get("goneFolderIds") {
        Some(Value::Array(items)) => {
            let mut ids: Vec<String> = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(text) => ids.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            ids
        }
        _ => return Err(invalid()),
    };
    let mut file_ids: Vec<Value> = Vec::new();
    for item in entries {
        let folder_id = string_field(item, "folderId")?;
        if !gone.contains(&folder_id) {
            file_ids.push(Value::String(string_field(item, "fileId")?));
        }
    }
    let mut result = Map::new();
    result.insert("fileIds".to_string(), Value::Array(file_ids));
    Ok(Value::Object(result))
}

fn kept_filter(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let verdict_list = verdicts(request, "verdicts")?;
    if verdict_list.len() != entries.len() {
        return Err(invalid());
    }
    let mut kept: Vec<Value> = Vec::new();
    let mut needs: Vec<Value> = Vec::new();
    for (index, _item) in entries.iter().enumerate() {
        match verdict_list[index] {
            Some(true) => kept.push(Value::from(index as u64)),
            Some(false) => {}
            None => needs.push(Value::from(index as u64)),
        }
    }
    let mut result = Map::new();
    result.insert("kept".to_string(), Value::Array(kept));
    result.insert("needs".to_string(), Value::Array(needs));
    Ok(Value::Object(result))
}

fn gone_agents(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let living = verdicts(request, "living")?;
    if living.len() != entries.len() {
        return Err(invalid());
    }
    let mut gone: Vec<String> = Vec::new();
    let mut needs: Vec<Value> = Vec::new();
    for (index, item) in entries.iter().enumerate() {
        let agent_id = string_field(item, "agentId")?;
        match living[index] {
            Some(true) => {}
            Some(false) => {
                if !gone.contains(&agent_id) {
                    gone.push(agent_id);
                }
            }
            None => needs.push(Value::from(index as u64)),
        }
    }
    let mut result = Map::new();
    result.insert(
        "gone".to_string(),
        Value::Array(gone.into_iter().map(Value::String).collect()),
    );
    result.insert("needs".to_string(), Value::Array(needs));
    Ok(Value::Object(result))
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn folder_path_names(request: &Value) -> Result<Value, String> {
    let path = string_field(request, "path")?;
    let levels_limit = request
        .get("levelsLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let name_limit = request
        .get("nameLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let names: Vec<String> = path
        .split('/')
        .map(js_trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    let refusal = if names.is_empty() {
        Some("folder must name a Library folder, such as \"Reports/2026\".".to_string())
    } else if names.len() as u64 > levels_limit {
        Some(format!("A Library folder path has at most {levels_limit} levels."))
    } else if names.iter().any(|name| utf16_len(name) as u64 > name_limit) {
        Some(format!("A Library folder name has at most {name_limit} characters."))
    } else {
        None
    };
    let mut out = Map::new();
    if let Some(message) = refusal {
        out.insert("error".to_string(), Value::String(message));
        return Ok(Value::Object(out));
    }
    out.insert(
        "names".to_string(),
        Value::Array(names.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(out))
}

fn path_text(request: &Value) -> Result<Value, String> {
    let names = match request.get("names") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut parts = Vec::new();
    for item in names {
        match item {
            Value::String(text) => parts.push(text.as_str()),
            _ => return Err(invalid()),
        }
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(parts.join("/")));
    Ok(Value::Object(out))
}

fn own_folder(request: &Value) -> Result<Value, String> {
    let segments = match request.get("loweredNames") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let candidates = match request.get("candidates") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut parent_id: Option<String> = None;
    let mut found_index: Option<usize> = None;
    for segment in segments {
        let Some(wanted) = segment.as_str() else {
            return Err(invalid());
        };
        let mut next: Option<(usize, String)> = None;
        for (index, candidate) in candidates.iter().enumerate() {
            let candidate_parent = match candidate.get("parentId") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let candidate_name = match candidate.get("nameLowered").and_then(Value::as_str) {
                Some(text) => text,
                None => continue,
            };
            if candidate_parent == parent_id && candidate_name == wanted {
                let id = candidate
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?
                    .to_string();
                next = Some((index, id));
                break;
            }
        }
        match next {
            Some((index, id)) => {
                found_index = Some(index);
                parent_id = Some(id);
            }
            None => return Err(invalid()),
        }
    }
    let Some(index) = found_index else {
        return Err(invalid());
    };
    let mut out = Map::new();
    out.insert("index".to_string(), Value::from(index as u64));
    Ok(Value::Object(out))
}

fn refusal_reason(request: &Value) -> Result<Value, String> {
    let is_error = request.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let has_code = request.get("hasCode").and_then(Value::as_bool).unwrap_or(false);
    let fallback = string_field(request, "fallback")?;
    let value = if is_error && !has_code {
        string_field(request, "message")?
    } else {
        fallback
    };
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(out))
}

fn list_folders(request: &Value) -> Result<Value, String> {
    let agent_id = string_field(request, "agentId")?;
    let own_ids = match request.get("ownIds") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<String>>(),
        _ => return Err(invalid()),
    };
    let listed = match request.get("listed") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let top_present = request.get("topIndex").and_then(Value::as_i64).is_some_and(|index| index >= 0);
    let stored_files = match request.get("storedFiles") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let placement: Vec<(String, String)> = match request.get("placement") {
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                let pair = item.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                out.push((
                    pair[0].as_str().ok_or_else(invalid)?.to_string(),
                    pair[1].as_str().ok_or_else(invalid)?.to_string(),
                ));
            }
            out
        }
        _ => return Err(invalid()),
    };
    let file_agents = match request.get("fileAgents") {
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                let pair = item.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                let agent = match &pair[1] {
                    Value::String(text) => Some(text.clone()),
                    Value::Null => None,
                    _ => return Err(invalid()),
                };
                out.push((pair[0].as_str().ok_or_else(invalid)?.to_string(), agent));
            }
            out
        }
        _ => return Err(invalid()),
    };
    let file_workflows = match request.get("fileWorkflows") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let limit = request
        .get("limit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let lookup = |entries: &[(String, String)], id: &str| -> Option<String> {
        entries.iter().find(|(key, _)| key == id).map(|(_, value)| value.clone())
    };
    let workflow_for = |id: &str| -> Option<Value> {
        file_workflows.iter().find_map(|entry| {
            let pair = entry.as_array()?;
            if pair.len() == 2 && pair[0].as_str() == Some(id) {
                Some(pair[1].clone())
            } else {
                None
            }
        })
    };
    let mut files_by_folder: Vec<(String, Vec<Value>)> = Vec::new();
    let mut unfiled: Vec<Value> = Vec::new();
    let mut by_workflow: Vec<(String, Value, Vec<Value>)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for stored in &stored_files {
        let id = stored.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        if seen.iter().any(|existing| existing == id) {
            continue;
        }
        seen.push(id.to_string());
        let file = stored.clone();
        let folder_id = lookup(&placement, id);
        if let Some(folder_id) = &folder_id
            && own_ids.iter().any(|own| own == folder_id)
        {
            match files_by_folder.iter().position(|(key, _)| key == folder_id) {
                Some(position) => files_by_folder[position].1.push(file),
                None => files_by_folder.push((folder_id.clone(), vec![file])),
            }
            continue;
        }
        if folder_id.is_none() {
            let agent = file_agents
                .iter()
                .find(|(key, _)| key == id)
                .and_then(|(_, value)| value.clone());
            if agent.as_deref() == Some(agent_id.as_str()) {
                unfiled.push(file);
                continue;
            }
            let Some(workflow) = workflow_for(id) else {
                continue;
            };
            let workflow_id = workflow
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?
                .to_string();
            match by_workflow.iter().position(|(key, _, _)| key == &workflow_id) {
                Some(position) => by_workflow[position].2.push(file),
                None => by_workflow.push((workflow_id, workflow, vec![file])),
            }
        }
    }
    let mut room = limit;
    let mut take = |all: &[Value]| -> Vec<Value> {
        let count = room.min(all.len());
        room -= count;
        all[..count].to_vec()
    };
    let loose = if top_present {
        None
    } else {
        let files = take(&unfiled);
        let count = unfiled.len();
        Some((count, files))
    };
    let mut folders_out = Vec::new();
    for entry in &listed {
        let folder_id = entry.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        let path = entry.get("path").and_then(Value::as_str).ok_or_else(invalid)?;
        let all = files_by_folder
            .iter()
            .find(|(key, _)| key == folder_id)
            .map(|(_, files)| files.clone())
            .unwrap_or_default();
        let files = take(&all);
        let mut folder_out = Map::new();
        folder_out.insert("path".to_string(), Value::String(path.to_string()));
        folder_out.insert("fileCount".to_string(), Value::from(all.len() as u64));
        folder_out.insert("files".to_string(), Value::Array(files));
        folders_out.push(Value::Object(folder_out));
    }
    let mut workflow_files_out = Vec::new();
    if !top_present {
        for (_, workflow, files) in &by_workflow {
            let taken = take(files);
            let mut group = Map::new();
            group.insert(
                "workflow".to_string(),
                Value::String(workflow.get("name").and_then(Value::as_str).ok_or_else(invalid)?.to_string()),
            );
            group.insert(
                "workflowFolder".to_string(),
                match workflow.get("folder") {
                    Some(Value::Object(folder)) => Value::String(
                        folder.get("name").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                    ),
                    _ => Value::Null,
                },
            );
            group.insert("fileCount".to_string(), Value::from(files.len() as u64));
            group.insert("files".to_string(), Value::Array(taken));
            workflow_files_out.push(Value::Object(group));
        }
    }
    let truncated = folders_out.iter().any(|entry| {
        entry.get("files").and_then(Value::as_array).map_or(0, Vec::len)
            < entry.get("fileCount").and_then(Value::as_u64).unwrap_or(0) as usize
    }) || loose.as_ref().is_some_and(|(count, files)| files.len() < *count)
        || workflow_files_out.iter().any(|entry| {
            entry.get("files").and_then(Value::as_array).map_or(0, Vec::len)
                < entry.get("fileCount").and_then(Value::as_u64).unwrap_or(0) as usize
        });
    let mut out = Map::new();
    out.insert("folders".to_string(), Value::Array(folders_out));
    if let Some((count, files)) = loose {
        let mut loose_out = Map::new();
        loose_out.insert("fileCount".to_string(), Value::from(count as u64));
        loose_out.insert("files".to_string(), Value::Array(files));
        out.insert("unfiled".to_string(), Value::Object(loose_out));
    }
    if !workflow_files_out.is_empty() {
        out.insert("workflowFiles".to_string(), Value::Array(workflow_files_out));
    }
    out.insert("truncated".to_string(), Value::Bool(truncated));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "goneFolderIds" => gone_folder_ids(&request),
        "refusalText" => {
            let reason = request.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
            let limits = request.get("limits").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let limit_of = |key: &str| -> Value { limits.get(key).cloned().unwrap_or(Value::Null) };
            let rendered = match reason.as_str() {
                "name" => serde_json::json!({ "key": "name", "limit": limit_of("name") }),
                "folder-limit" => serde_json::json!({ "key": "folderLimit", "limit": limit_of("folders") }),
                "file-limit" => serde_json::json!({ "key": "fileLimit" }),
                "too-deep" => serde_json::json!({ "key": "tooDeep", "limit": limit_of("levels") }),
                "unknown-agent" => serde_json::json!({ "key": "unknownAgent" }),
                "unknown-folder" => serde_json::json!({ "key": "unknownFolder" }),
                "unknown-file" => serde_json::json!({ "key": "unknownFile" }),
                "other-agent" => serde_json::json!({ "key": "otherAgent" }),
                "into-itself" => serde_json::json!({ "key": "intoItself" }),
                "taken-id" => serde_json::json!({ "key": "takenId" }),
                _ => serde_json::json!({ "key": text_of(&limits, "fallback") }),
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "keptPlacements" => kept_placements(&request),
        "keptFilter" => kept_filter(&request),
        "goneAgents" => gone_agents(&request),
        "folderPathNames" => folder_path_names(&request),
        "organizePlan" => {
            let action = request.get("action").and_then(Value::as_str).unwrap_or("").to_string();
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            let plan_error = |message: String| -> Result<Value, String> {
                finish(serde_json::json!({ "kind": "error", "error": message }))
            };
            let own: Vec<Value> = request.get("ownFolders").and_then(Value::as_array).cloned().unwrap_or_default();
            fn record_of<'a>(value: &'a Value) -> &'a Map<String, Value> {
                static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
                value.as_object().unwrap_or_else(|| EMPTY.get_or_init(Map::new))
            }
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let opt_text = |record: &Map<String, Value>, key: &str| -> Option<String> {
                record.get(key).and_then(Value::as_str).map(|text| text.to_string())
            };
            let levels_limit = request.get("levelsLimit").and_then(Value::as_i64).unwrap_or(0);
            let name_limit = request.get("nameLimit").and_then(Value::as_i64).unwrap_or(0);
            let path_names = |path: &str| -> Result<Vec<String>, String> {
                let names: Vec<String> = path
                    .split('/')
                    .map(|name| js_trim(name).to_string())
                    .filter(|name| !name.is_empty())
                    .collect();
                if names.is_empty() {
                    return Err("folder must name a Library folder, such as \"Reports/2026\".".to_string());
                }
                if names.len() as i64 > levels_limit {
                    return Err(format!("A Library folder path has at most {levels_limit} levels."));
                }
                if names.iter().any(|name| utf16_len(name) as i64 > name_limit) {
                    return Err(format!("A Library folder name has at most {name_limit} characters."));
                }
                Ok(names)
            };
            let folder_path = |folder_id: &str| -> String {
                let mut names: Vec<String> = Vec::new();
                let mut current: Option<String> = Some(folder_id.to_string());
                let mut guard = 0usize;
                while let Some(id) = current {
                    guard += 1;
                    if guard > 1000 {
                        break;
                    }
                    let Some(folder) = own.iter().find_map(|entry| {
                        let record = record_of(entry);
                        if text_of(record, "id") == id {
                            Some(record.clone())
                        } else {
                            None
                        }
                    }) else {
                        break;
                    };
                    names.push(text_of(&folder, "name"));
                    current = opt_text(&folder, "parentId");
                }
                names.reverse();
                names.join("/")
            };
            let own_folder = |path: &str| -> Result<Map<String, Value>, String> {
                let names = path_names(path)?;
                let mut found: Option<Map<String, Value>> = None;
                for name in &names {
                    let wanted = name.to_lowercase();
                    let parent_id = found.as_ref().and_then(|folder| opt_text(folder, "id"));
                    let next = own.iter().find_map(|entry| {
                        let record = record_of(entry);
                        if opt_text(record, "parentId") == parent_id
                            && text_of(record, "name").to_lowercase() == wanted
                        {
                            Some(record.clone())
                        } else {
                            None
                        }
                    });
                    found = next;
                    if found.is_none() {
                        break;
                    }
                }
                match found {
                    Some(folder) => Ok(folder),
                    None => Err(format!(
                        "You have no Library folder \"{path}\". Call list_library_folders with no folder to see your folders."
                    )),
                }
            };
            let required_text = |record: &Map<String, Value>, key: &str, field: &str| -> Result<String, String> {
                match opt_text(record, key) {
                    Some(text) => Ok(text),
                    None => Err(format!("{action} needs {field}.")),
                }
            };
            let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
            let free_name_error = |parent_id: &Option<String>, name: &str, exclude_id: &str| -> Option<String> {
                let wanted = js_trim(name).to_lowercase();
                for entry in &own {
                    let record = record_of(entry);
                    if text_of(record, "id") != exclude_id
                        && opt_text(record, "parentId") == *parent_id
                        && text_of(record, "name").to_lowercase() == wanted
                    {
                        return Some(format!(
                            "You already have a Library folder \"{}\".",
                            folder_path(&text_of(record, "id"))
                        ));
                    }
                }
                None
            };
            let files_plan = |request: &Value| -> Result<Vec<String>, String> {
                let Some(plan) = request.get("filesPlan").and_then(Value::as_object) else {
                    return Ok(Vec::new());
                };
                if let Some(message) = plan.get("error").and_then(Value::as_str) {
                    return Err(message.to_string());
                }
                Ok(plan
                    .get("fileIds")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                    .unwrap_or_default())
            };
            let rendered: Value = match action.as_str() {
                "create" | "place" => {
                    let names_value = request
                        .get("namesResult")
                        .and_then(Value::as_object)
                        .cloned()
                        .or_else(|| {
                            let args = request.get("args").and_then(Value::as_object)?;
                            let computed: Value = if action.as_str() == "create" {
                                match required_text(args, "folder", "folder") {
                                    Ok(path) => match folder_path_names(&serde_json::json!({
                                        "path": path,
                                        "levelsLimit": request.get("levelsLimit")?,
                                        "nameLimit": request.get("nameLimit")?,
                                    })) {
                                        Ok(out) => serde_json::json!({"names": out.get("names")?.clone()}),
                                        Err(_) => serde_json::json!({"error": "Native operation is unavailable."}),
                                    },
                                    Err(message) => serde_json::json!({"error": message}),
                                }
                            } else {
                                match args.get("to") {
                                    None | Some(Value::Null) => serde_json::json!({"names": Value::Null}),
                                    Some(Value::String(path)) => {
                                        if path.split('/').all(|part| js_trim(part).is_empty()) {
                                            serde_json::json!({"names": Value::Null})
                                        } else {
                                            match folder_path_names(&serde_json::json!({
                                                "path": path,
                                                "levelsLimit": request.get("levelsLimit")?,
                                                "nameLimit": request.get("nameLimit")?,
                                            })) {
                                                Ok(out) => serde_json::json!({"names": out.get("names")?.clone()}),
                                                Err(_) => serde_json::json!({"error": "Native operation is unavailable."}),
                                            }
                                        }
                                    }
                                    Some(_) => serde_json::json!({"names": Value::Null}),
                                }
                            };
                            computed.as_object().cloned()
                        });
                    if let Some(message) = names_value
                        .as_ref()
                        .and_then(|attempt| attempt.get("error"))
                        .and_then(Value::as_str)
                    {
                        return plan_error(message.to_string());
                    }
                    let file_ids = match files_plan(&request) {
                        Ok(ids) => ids,
                        Err(message) => return plan_error(message),
                    };
                    match names_value.and_then(|attempt| attempt.get("names").cloned()) {
                        Some(Value::Array(names)) => serde_json::json!({
                            "kind": "placePath",
                            "names": names,
                            "fileIds": file_ids,
                        }),
                        _ => serde_json::json!({ "kind": "placeNull", "fileIds": file_ids }),
                    }
                }
                "rename" => {
                    let folder_arg = match required_text(&args, "folder", "folder") {
                        Ok(text) => text,
                        Err(message) => return plan_error(message),
                    };
                    let folder = match own_folder(&folder_arg) {
                        Ok(folder) => folder,
                        Err(message) => return plan_error(message),
                    };
                    let name = match required_text(&args, "name", "name") {
                        Ok(text) => text,
                        Err(message) => return plan_error(message),
                    };
                    if name.contains('/') {
                        return plan_error("A Library folder name cannot have a slash.".to_string());
                    }
                    let folder_id = text_of(&folder, "id");
                    if let Some(message) =
                        free_name_error(&opt_text(&folder, "parentId"), &name, &folder_id)
                    {
                        return plan_error(message);
                    }
                    serde_json::json!({
                        "kind": "rename",
                        "folderId": folder_id,
                        "name": name,
                        "wasPath": folder_path(&folder_id),
                    })
                }
                "move" => {
                    let folder_arg = match required_text(&args, "folder", "folder") {
                        Ok(text) => text,
                        Err(message) => return plan_error(message),
                    };
                    let folder = match own_folder(&folder_arg) {
                        Ok(folder) => folder,
                        Err(message) => return plan_error(message),
                    };
                    let parent_id: Option<String> =
                        match request.get("toIsNull").and_then(Value::as_bool) {
                            Some(true) => None,
                            _ => {
                                let to_arg = match required_text(&args, "to", "to") {
                                    Ok(text) => text,
                                    Err(message) => return plan_error(message),
                                };
                                match own_folder(&to_arg) {
                                    Ok(parent) => Some(text_of(&parent, "id")),
                                    Err(message) => return plan_error(message),
                                }
                            }
                        };
                    let folder_id = text_of(&folder, "id");
                    if let Some(message) =
                        free_name_error(&parent_id, &text_of(&folder, "name"), &folder_id)
                    {
                        return plan_error(message);
                    }
                    serde_json::json!({
                        "kind": "move",
                        "folderId": folder_id,
                        "parentId": parent_id,
                        "wasPath": folder_path(&folder_id),
                    })
                }
                "delete" => {
                    let folder_arg = match required_text(&args, "folder", "folder") {
                        Ok(text) => text,
                        Err(message) => return plan_error(message),
                    };
                    let folder = match own_folder(&folder_arg) {
                        Ok(folder) => folder,
                        Err(message) => return plan_error(message),
                    };
                    let folder_id = text_of(&folder, "id");
                    let mut branch: Vec<String> = vec![folder_id.clone()];
                    let mut index = 0usize;
                    while index < branch.len() {
                        let parent = branch[index].clone();
                        for entry in &own {
                            let record = record_of(entry);
                            if opt_text(record, "parentId").as_deref() == Some(parent.as_str()) {
                                let child = text_of(record, "id");
                                if !branch.contains(&child) {
                                    branch.push(child);
                                }
                            }
                        }
                        index += 1;
                    }
                    let placement = request.get("placement").and_then(Value::as_object).cloned().unwrap_or_default();
                    let files_in_no_folder = placement
                        .values()
                        .filter(|value| value.as_str().is_some_and(|folder| branch.contains(&folder.to_string())))
                        .count();
                    serde_json::json!({
                        "kind": "delete",
                        "folderId": folder_id,
                        "deletedPath": folder_path(&folder_id),
                        "foldersDeleted": branch.len(),
                        "filesInNoFolder": files_in_no_folder,
                    })
                }
                _ => return plan_error(format!("Unknown organize action {action}.")),
            };
            finish(rendered)
        }
        "pathText" => path_text(&request),
        "ownFolder" => own_folder(&request),
        "refusalReason" => refusal_reason(&request),
        "listFolders" => list_folders(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_library_folders_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_library_folders_next(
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
