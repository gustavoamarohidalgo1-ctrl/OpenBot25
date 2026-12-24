use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_line_terminator(item: char) -> bool {
    matches!(item, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn glob_matches(pattern: &str, name: &str) -> bool {
    let pattern_chars: Vec<char> = pattern.chars().collect();
    let name_chars: Vec<char> = name.chars().collect();
    let mut pattern_index = 0;
    let mut name_index = 0;
    let mut star: Option<usize> = None;
    let mut star_next = 0;
    while name_index < name_chars.len() {
        if pattern_index < pattern_chars.len()
            && (pattern_chars[pattern_index] == name_chars[name_index]
                || (pattern_chars[pattern_index] == '?' && !is_line_terminator(name_chars[name_index])))
        {
            pattern_index += 1;
            name_index += 1;
        } else if pattern_index < pattern_chars.len() && pattern_chars[pattern_index] == '*' {
            star = Some(pattern_index);
            star_next = name_index;
            pattern_index += 1;
        } else if let Some(star_index) = star {
            if is_line_terminator(name_chars[star_next]) {
                return false;
            }
            pattern_index = star_index + 1;
            star_next += 1;
            name_index = star_next;
        } else {
            return false;
        }
    }
    while pattern_index < pattern_chars.len() && pattern_chars[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern_chars.len()
}

fn string_end(chars: &[char], start: usize) -> usize {
    let mut end = start + 1;
    while end < chars.len() && chars[end] != '"' {
        end += if chars[end] == '\\' { 2 } else { 1 };
    }
    end
}

fn remove_trailing_commas(segment: &str) -> String {
    let chars: Vec<char> = segment.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ',' {
            let mut lookahead = index + 1;
            while lookahead < chars.len() && matches!(chars[lookahead], ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r') {
                lookahead += 1;
            }
            if !(lookahead < chars.len() && matches!(chars[lookahead], '}' | ']')) {
                out.push(',');
            }
            index += 1;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn map_outside_strings(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut start = 0;
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '"' {
            index += 1;
            continue;
        }
        let end = string_end(&chars, index);
        let outside: String = chars[start..index].iter().collect();
        out.push_str(&remove_trailing_commas(&outside));
        let stop = (end + 1).min(chars.len());
        out.extend(&chars[index..stop]);
        start = end + 1;
        index = end + 1;
    }
    if start <= chars.len() {
        let outside: String = chars[start.min(chars.len())..].iter().collect();
        out.push_str(&remove_trailing_commas(&outside));
    }
    out
}

fn strip_jsonc(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let item = chars[index];
        if item == '"' {
            let end = string_end(&chars, index);
            let stop = (end + 1).min(chars.len());
            out.extend(&chars[index..stop]);
            index = end + 1;
        } else if item == '/' && chars.get(index + 1) == Some(&'/') {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
        } else if item == '/' && chars.get(index + 1) == Some(&'*') {
            let mut end = index + 2;
            let mut found = None;
            while end + 1 < chars.len() {
                if chars[end] == '*' && chars[end + 1] == '/' {
                    found = Some(end);
                    break;
                }
                end += 1;
            }
            index = found.map_or(chars.len(), |position| position + 2);
        } else {
            out.push(item);
            index += 1;
        }
    }
    map_outside_strings(&out)
}

fn collect_rules(config: &Map<String, Value>) -> Result<(Vec<String>, Vec<String>, bool), String> {
    let mut tools: Vec<String> = Vec::new();
    let mut skills: Vec<String> = Vec::new();
    let mut all_tools = false;
    fn add_tool(tools: &mut Vec<String>, all_tools: &mut bool, pattern: &str) {
        if pattern == "*" {
            *all_tools = true;
        } else {
            tools.push(pattern.to_string());
        }
    }
    match config.get("permission") {
        None | Some(Value::Null) => {}
        Some(Value::String(_)) => all_tools = true,
        Some(Value::Object(permission)) => {
            for (tool, rule) in permission {
                if tool != "skill" {
                    add_tool(&mut tools, &mut all_tools, tool);
                } else {
                    match rule {
                        Value::String(_) => skills.push("*".to_string()),
                        Value::Object(record) => skills.extend(record.keys().cloned()),
                        _ => return Err("invalidRequest".to_string()),
                    }
                }
            }
        }
        Some(_) => return Err("invalidRequest".to_string()),
    }
    match config.get("permissions") {
        None | Some(Value::Null) => {}
        Some(Value::Array(rules)) => {
            for rule in rules {
                let rule = rule.as_object().ok_or_else(|| "invalidRequest".to_string())?;
                let action = rule.get("action").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                if action != "skill" {
                    add_tool(&mut tools, &mut all_tools, action);
                } else {
                    match rule.get("resource") {
                        Some(Value::String(resource)) => skills.push(resource.clone()),
                        None | Some(Value::Null) => skills.push("*".to_string()),
                        Some(_) => return Err("invalidRequest".to_string()),
                    }
                }
            }
        }
        Some(_) => return Err("invalidRequest".to_string()),
    }
    match config.get("tools") {
        None | Some(Value::Null) => {}
        Some(Value::Object(tools_record)) => {
            for tool in tools_record.keys() {
                add_tool(&mut tools, &mut all_tools, tool);
            }
        }
        Some(_) => return Err("invalidRequest".to_string()),
    }
    Ok((tools, skills, all_tools))
}

fn string_list(value: Option<&Value>) -> Result<Vec<String>, String> {
    match value {
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                out.push(item.as_str().ok_or_else(|| "invalidRequest".to_string())?.to_string());
            }
            Ok(out)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn named(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|pattern| glob_matches(pattern, name))
}

type LayerDecision = (Vec<String>, Vec<String>, Vec<String>);

fn defaults_layer(
    rules: &Map<String, Value>,
    web_search: bool,
    asks_before_changes: bool,
) -> Result<Option<LayerDecision>, String> {
    let tools = string_list(rules.get("tools"))?;
    let skills = string_list(rules.get("skills"))?;
    let all_tools = rules.get("allTools").and_then(Value::as_bool).ok_or_else(|| "invalidRequest".to_string())?;
    let included_tools: Vec<String> = ["question", "opencode_list_mcp_resources", "opencode_read_mcp_resource"]
        .into_iter()
        .filter(|tool| !named(&tools, tool))
        .map(str::to_string)
        .collect();
    let approvals: Vec<String> = if asks_before_changes && !all_tools {
        [("bash", &["bash", "shell"][..]), ("edit", &["edit", "write", "patch"][..])]
            .into_iter()
            .filter(|(_, names)| !names.iter().any(|name| named(&tools, name)))
            .map(|(tool, _)| tool.to_string())
            .collect()
    } else {
        Vec::new()
    };
    let included_skills: Vec<String> = ["report", "opencode"]
        .into_iter()
        .filter(|skill| !named(&skills, skill))
        .map(str::to_string)
        .collect();
    let has_rules = !included_tools.is_empty() || !approvals.is_empty() || !included_skills.is_empty();
    if !has_rules && !web_search {
        return Ok(None);
    }
    Ok(Some((included_tools, approvals, included_skills)))
}

fn media_setup_decision(text: &str) -> (bool, bool, Vec<String>) {
    let stripped = strip_jsonc(text);
    let Ok(parsed) = serde_json::from_str::<Value>(&stripped) else {
        return (true, false, Vec::new());
    };
    let Some(top) = parsed.as_object() else {
        return (true, false, Vec::new());
    };
    let mut experimental = false;
    if let Some(value) = top.get("experimental") {
        let Some(record) = value.as_object() else {
            return (true, false, Vec::new());
        };
        experimental = record.contains_key("image_generate") || record.contains_key("video_generate");
    }
    let mut candidates: Vec<String> = Vec::new();
    if let Some(provider) = top.get("provider") {
        let Some(providers) = provider.as_object() else {
            return (true, false, Vec::new());
        };
        for (id, entry) in providers {
            let Some(entry) = entry.as_object() else {
                return (true, false, Vec::new());
            };
            match entry.get("options") {
                None => {}
                Some(Value::Object(options)) => match options.get("apiKey") {
                    None => {}
                    Some(Value::String(api_key)) => {
                        if !api_key.trim().is_empty() {
                            candidates.push(id.clone());
                        }
                    }
                    Some(_) => return (true, false, Vec::new()),
                },
                Some(_) => return (true, false, Vec::new()),
            }
        }
    }
    (false, experimental, candidates)
}

fn all_finite(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.as_f64().is_some_and(|item| item.is_finite()),
        Value::Array(items) => items.iter().all(all_finite),
        Value::Object(record) => record.values().all(all_finite),
        _ => true,
    }
}

fn latest_experimental(texts: &[Value]) -> Map<String, Value> {
    let mut latest = Map::new();
    for item in texts {
        let Some(text) = item.as_str() else {
            continue;
        };
        let stripped = strip_jsonc(text);
        let Ok(parsed) = serde_json::from_str::<Value>(&stripped) else {
            continue;
        };
        let Some(top) = parsed.as_object() else {
            continue;
        };
        if let Some(Value::Object(experimental)) = top.get("experimental")
            && experimental.values().all(all_finite)
        {
            latest = experimental.clone();
        }
    }
    latest
}

fn join_normalized(root: &str, rest: &str) -> String {
    let combined = if root.is_empty() {
        rest.to_string()
    } else if root.ends_with('/') {
        format!("{root}{rest}")
    } else {
        format!("{root}/{rest}")
    };
    let absolute = combined.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if absolute {
        format!("/{}", parts.join("/"))
    } else if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn global_config_folders(xdg: Option<&str>, config_dir: Option<&str>, home: &str) -> Vec<String> {
    let base = match xdg {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => join_normalized(home, ".config"),
    };
    let mut folders = vec![join_normalized(&base, "opencode")];
    if let Some(dir) = config_dir
        && !folders.iter().any(|folder| folder == dir)
    {
        folders.push(dir.to_string());
    }
    folders
}

fn clean_permission_rules(record: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    match record.get("permission") {
        None => {}
        Some(Value::String(text)) => {
            out.insert("permission".to_string(), Value::String(text.clone()));
        }
        Some(Value::Object(permission)) => {
            for value in permission.values() {
                match value {
                    Value::String(_) => {}
                    Value::Object(nested) => {
                        if !nested.values().all(|entry| entry.is_string()) {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
            out.insert("permission".to_string(), Value::Object(permission.clone()));
        }
        Some(_) => return None,
    }
    match record.get("permissions") {
        None => {}
        Some(Value::Array(entries)) => {
            let mut cleaned: Vec<Value> = Vec::new();
            for entry in entries {
                let entry = entry.as_object()?;
                let action = entry.get("action")?.as_str()?;
                let mut clean_entry = Map::new();
                clean_entry.insert("action".to_string(), Value::String(action.to_string()));
                match entry.get("resource") {
                    None => {}
                    Some(Value::String(resource)) => {
                        clean_entry.insert("resource".to_string(), Value::String(resource.clone()));
                    }
                    Some(_) => return None,
                }
                cleaned.push(Value::Object(clean_entry));
            }
            out.insert("permissions".to_string(), Value::Array(cleaned));
        }
        Some(_) => return None,
    }
    match record.get("tools") {
        None => {}
        Some(Value::Object(tools)) => {
            if !tools.values().all(|value| value.is_boolean()) {
                return None;
            }
            out.insert("tools".to_string(), Value::Object(tools.clone()));
        }
        Some(_) => return None,
    }
    Some(out)
}

fn decode_user_config(text: &str) -> Value {
    let stripped = strip_jsonc(text);
    let Ok(parsed) = serde_json::from_str::<Value>(&stripped) else {
        return Value::Null;
    };
    let Some(top) = parsed.as_object() else {
        return Value::Null;
    };
    let Some(mut out) = clean_permission_rules(top) else {
        return Value::Null;
    };
    if let Some(websearch) = top.get("websearch") {
        out.insert("websearch".to_string(), websearch.clone());
    }
    for key in ["agent", "agents"] {
        match top.get(key) {
            None => {}
            Some(Value::Object(records)) => {
                let mut cleaned = Map::new();
                for (name, value) in records {
                    let Some(record) = value.as_object() else {
                        return Value::Null;
                    };
                    let Some(clean) = clean_permission_rules(record) else {
                        return Value::Null;
                    };
                    cleaned.insert(name.clone(), Value::Object(clean));
                }
                out.insert(key.to_string(), Value::Object(cleaned));
            }
            Some(_) => return Value::Null,
        }
    }
    Value::Object(out)
}

fn defaults_layer_config(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let rules = record.get("rules").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let web_search = record
        .get("webSearch")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let asks = record
        .get("asksBeforeChanges")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let layer = defaults_layer(rules, web_search, asks)?;
    let text = match layer {
        None => "null".to_string(),
        Some((tools, approvals, skills)) => {
            let mut permission = Map::new();
            for tool in tools {
                permission.insert(tool, Value::String("deny".to_string()));
            }
            for tool in approvals {
                permission.insert(tool, Value::String("ask".to_string()));
            }
            let mut skill_map = Map::new();
            for skill in skills {
                skill_map.insert(skill, Value::String("deny".to_string()));
            }
            if !skill_map.is_empty() {
                permission.insert("skill".to_string(), Value::Object(skill_map));
            }
            let mut layer_map = Map::new();
            if !permission.is_empty() {
                layer_map.insert("permission".to_string(), Value::Object(permission));
            }
            if web_search {
                let mut web = Map::new();
                web.insert("provider".to_string(), Value::String("random".to_string()));
                layer_map.insert("websearch".to_string(), Value::Object(web));
            }
            Value::Object(layer_map).to_string()
        }
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "matches" => {
            let pattern = record.get("pattern").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let name = record.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("matched".to_string(), Value::Bool(glob_matches(pattern, name)));
        }
        "collectRules" => {
            let config = record.get("config").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
            let (tools, skills, all_tools) = collect_rules(config)?;
            result.insert("tools".to_string(), Value::Array(tools.into_iter().map(Value::String).collect()));
            result.insert("skills".to_string(), Value::Array(skills.into_iter().map(Value::String).collect()));
            result.insert("allTools".to_string(), Value::Bool(all_tools));
            result.insert("collected".to_string(), Value::Bool(true));
        }
        "decodeUserConfig" => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("config".to_string(), decode_user_config(text));
        }
        "latestExperimental" => {
            let texts = record.get("texts").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("experimental".to_string(), Value::Object(latest_experimental(texts)));
        }
        "globalConfigFolders" => {
            let home = record.get("home").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let xdg = match record.get("xdg") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return Err("invalidRequest".to_string()),
            };
            let config_dir = match record.get("configDir") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return Err("invalidRequest".to_string()),
            };
            result.insert(
                "folders".to_string(),
                Value::Array(global_config_folders(xdg, config_dir, home).into_iter().map(Value::String).collect()),
            );
        }
        "defaultsLayerConfig" => {
            let computed = defaults_layer_config(&request)?;
            if let Some(value) = computed.get("value") {
                result.insert("value".to_string(), value.clone());
            }
        }
        "defaultsLayer" => {
            let rules = record.get("rules").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
            let web_search = record.get("webSearch").and_then(Value::as_bool).ok_or_else(|| "invalidRequest".to_string())?;
            let asks = record
                .get("asksBeforeChanges")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let layer = defaults_layer(rules, web_search, asks)?;
            result.insert(
                "layer".to_string(),
                match layer {
                    Some((tools, approvals, skills)) => {
                        let mut inner = Map::new();
                        inner.insert("tools".to_string(), Value::Array(tools.into_iter().map(Value::String).collect()));
                        inner.insert(
                            "approvals".to_string(),
                            Value::Array(approvals.into_iter().map(Value::String).collect()),
                        );
                        inner.insert("skills".to_string(), Value::Array(skills.into_iter().map(Value::String).collect()));
                        inner.insert("webSearch".to_string(), Value::Bool(web_search));
                        Value::Object(inner)
                    }
                    None => Value::Null,
                },
            );
        }
        "configMediaSetup" => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let (fallback, experimental, candidates) = media_setup_decision(text);
            result.insert("fallback".to_string(), Value::Bool(fallback));
            result.insert("experimental".to_string(), Value::Bool(experimental));
            result.insert(
                "candidateIds".to_string(),
                Value::Array(candidates.into_iter().map(Value::String).collect()),
            );
        }
        "stripJsonc" => {
            let text = record.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("text".to_string(), Value::String(strip_jsonc(text)));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_opencode_defaults_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_opencode_defaults_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
