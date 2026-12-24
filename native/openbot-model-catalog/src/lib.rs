use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_older_listing(
    hidden: Option<bool>,
    upgrade: Option<&str>,
    model: Option<&str>,
    listed: &[Value],
) -> Result<bool, String> {
    if hidden == Some(true) {
        return Ok(true);
    }
    let Some(target) = upgrade else {
        return Ok(false);
    };
    if Some(target) == model {
        return Ok(false);
    }
    for item in listed {
        let Some(pair) = item.as_array() else {
            return Err("invalidRequest".to_string());
        };
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let Some(id) = pair[0].as_str() else {
            return Err("invalidRequest".to_string());
        };
        if id == target {
            return Ok(pair[1].as_bool() != Some(true));
        }
    }
    Ok(false)
}

fn bundled_models() -> Result<&'static Value, String> {
    static MODELS: std::sync::OnceLock<Option<Value>> = std::sync::OnceLock::new();
    MODELS
        .get_or_init(|| serde_json::from_str(include_str!("../fallbacks.json")).ok())
        .as_ref()
        .ok_or_else(|| "invalidRequest".to_string())
}

fn bundled_model(request: &Value) -> Result<Value, String> {
    let provider = request["provider"]
        .as_str()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let model_id = request["modelId"]
        .as_str()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let catalog = bundled_models()?;
    let entries = |key: &str| {
        catalog[key]
            .as_array()
            .ok_or_else(|| "invalidRequest".to_string())
    };
    let found = entries("defaults")?
        .iter()
        .chain(entries("opencode")?)
        .enumerate()
        .find(|(_, model)| model["provider"] == provider && model["id"] == model_id);
    Ok(match found {
        Some((index, model)) => serde_json::json!({"index":index, "value":model}),
        None => serde_json::json!({"index":null,"value":null}),
    })
}

fn string_array_field(request: &Value, field: &str) -> Result<Vec<String>, String> {
    let Some(items) = request.get(field).and_then(Value::as_array) else {
        return Err(invalid());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(invalid());
        };
        out.push(text.to_string());
    }
    Ok(out)
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn optional_bool(request: &Value, field: &str) -> Result<Option<bool>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(invalid()),
    }
}

fn string_list(value: &Value, field: &str) -> Option<Vec<String>> {
    let items = value.get(field)?.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str()?.to_string());
    }
    Some(out)
}

fn catalog_entry<'a>(provider: &str, id: &str, entries: &'a [Value]) -> Option<&'a Value> {
    entries.iter().find(|item| {
        item.get("provider").and_then(Value::as_str) == Some(provider)
            && item.get("id").and_then(Value::as_str) == Some(id)
    })
}

fn fallback_for(provider: &str, id: &str, fallbacks: &[Value]) -> Result<Value, String> {
    if let Ok(catalog) = bundled_models() {
        for key in ["defaults", "opencode"] {
            if let Some(entries) = catalog.get(key).and_then(Value::as_array)
                && let Some(found) = catalog_entry(provider, id, entries)
            {
                return Ok(found.clone());
            }
        }
        return Ok(Value::Null);
    }
    Ok(catalog_entry(provider, id, fallbacks)
        .cloned()
        .unwrap_or(Value::Null))
}

fn display_name(name: &str, limit: usize) -> String {
    let mut units = 0;
    name.chars()
        .take_while(|character| {
            units += character.len_utf16();
            units <= limit
        })
        .collect()
}

fn first_nonempty(candidates: &[Option<String>], fallback: &str) -> String {
    for candidate in candidates {
        if let Some(text) = candidate
            && !text.is_empty()
        {
            return text.clone();
        }
    }
    fallback.to_string()
}

fn supported_efforts(values: &[Value], valid: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in values {
        let Some(text) = item.as_str() else {
            continue;
        };
        if valid.iter().any(|effort| effort == text) {
            out.push(text.to_string());
        }
    }
    out
}

fn is_older_model(
    model: &str,
    server: &Value,
    hidden: &std::collections::HashMap<String, bool>,
) -> bool {
    if server.get("hidden").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let Some(target) = server.get("upgrade").and_then(Value::as_str) else {
        return false;
    };
    if target == model {
        return false;
    }
    hidden
        .get(target)
        .is_some_and(|entry_hidden| !*entry_hidden)
}

fn build_server_model(
    server: &Value,
    provider: &str,
    provider_label: &str,
    fallbacks: &[Value],
    valid_efforts: &[String],
    name_limit: usize,
    hidden: &std::collections::HashMap<String, bool>,
) -> Result<Value, String> {
    let model = server
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let fallback = fallback_for(provider, model, fallbacks)?;
    let fallback_name = fallback
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let name_override = optional_string(server, "nameOverride")?;
    let display = optional_string(server, "displayName")?
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let raw_name = first_nonempty(
        &[
            name_override.filter(|text| !text.is_empty()),
            display,
            fallback_name,
        ],
        model,
    );
    let name = display_name(&raw_name, name_limit);
    let description = fallback
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{provider_label} model discovered from the local CLI."));
    let requested_default = optional_string(server, "defaultReasoningEffort")?;
    let default_effort = requested_default
        .filter(|effort| valid_efforts.iter().any(|valid| valid == effort))
        .or_else(|| {
            fallback
                .get("defaultReasoningEffort")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "medium".to_string());
    let listed_efforts: Vec<Value> = match server
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
    {
        Some(items) => items
            .iter()
            .filter_map(|item| item.get("reasoningEffort").cloned())
            .collect(),
        None => server
            .get("supportedEfforts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    let raw_efforts = supported_efforts(&listed_efforts, valid_efforts);
    let efforts = if raw_efforts.is_empty() {
        string_list(&fallback, "supportedReasoningEfforts")
            .unwrap_or_else(|| vec!["medium".to_string()])
    } else {
        raw_efforts
    };
    let mut option = Map::new();
    option.insert("provider".to_string(), Value::String(provider.to_string()));
    option.insert("id".to_string(), Value::String(model.to_string()));
    option.insert("name".to_string(), Value::String(name));
    option.insert("description".to_string(), Value::String(description));
    option.insert(
        "defaultReasoningEffort".to_string(),
        Value::String(default_effort),
    );
    option.insert(
        "supportedReasoningEfforts".to_string(),
        Value::Array(efforts.into_iter().map(Value::String).collect()),
    );
    if optional_bool(server, "reasoningEffortConfigurable")? == Some(false) {
        option.insert(
            "reasoningEffortConfigurable".to_string(),
            Value::Bool(false),
        );
    }
    if is_older_model(model, server, hidden) {
        option.insert("listing".to_string(), Value::String("older".to_string()));
    }
    if let Some(extra) = server.get("extra").and_then(Value::as_object) {
        for (key, value) in extra {
            option.insert(key.clone(), value.clone());
        }
    }
    Ok(Value::Object(option))
}

fn build_key_model(
    key_model: &Value,
    provider: &str,
    provider_label: &str,
    fallbacks: &[Value],
    name_limit: usize,
    server_ids: &std::collections::HashSet<String>,
) -> Result<Option<Value>, String> {
    let id = key_model
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if server_ids.contains(id) {
        return Ok(None);
    }
    let fallback = fallback_for(provider, id, fallbacks)?;
    let fallback_name = fallback
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let key_name = optional_string(key_model, "name")?;
    let raw_name = fallback_name
        .filter(|text| !text.is_empty())
        .or(key_name)
        .unwrap_or_default();
    let name = display_name(&raw_name, name_limit);
    let description = fallback
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{provider_label} model that the API key can use."));
    let default_effort = fallback
        .get("defaultReasoningEffort")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| "medium".to_string());
    let reasoning = optional_bool(key_model, "reasoning")?.unwrap_or(false);
    let supported = match string_list(&fallback, "supportedReasoningEfforts") {
        Some(values) => values,
        None if reasoning => vec!["low".to_string(), "medium".to_string(), "high".to_string()],
        None => vec!["medium".to_string()],
    };
    let mut option = Map::new();
    option.insert("provider".to_string(), Value::String(provider.to_string()));
    option.insert("id".to_string(), Value::String(id.to_string()));
    option.insert("name".to_string(), Value::String(name));
    option.insert("description".to_string(), Value::String(description));
    option.insert(
        "defaultReasoningEffort".to_string(),
        Value::String(default_effort),
    );
    option.insert(
        "supportedReasoningEfforts".to_string(),
        Value::Array(supported.into_iter().map(Value::String).collect()),
    );
    if !reasoning {
        option.insert(
            "reasoningEffortConfigurable".to_string(),
            Value::Bool(false),
        );
    }
    Ok(Some(Value::Object(option)))
}

fn looks_free_name(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    let Some(prefix) = lower.strip_suffix("free") else {
        return false;
    };
    match prefix.chars().next_back() {
        None => true,
        Some(character) => !character.is_ascii_alphanumeric() && character != '_',
    }
}

fn opencode_rank(
    provider: &str,
    id: &str,
    name: &str,
    recommended: &[String],
    free_ids: &[String],
) -> f64 {
    if provider != "opencode" {
        return 0.0;
    }
    let lower = id.trim().to_lowercase();
    let free = free_ids.iter().any(|known| known.to_lowercase() == lower) || looks_free_name(name);
    let place = recommended
        .iter()
        .position(|known| known.to_lowercase() == lower);
    let count = recommended.len() as f64;
    if free {
        place.map_or(count, |index| index as f64)
    } else if lower.starts_with("opencode/") || lower.starts_with("opencode-go/") {
        count + 1.0
    } else {
        count + 2.0
    }
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn model_version(name: &str) -> Option<Vec<f64>> {
    let bytes = name.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() {
        if !bytes[start].is_ascii_digit() {
            start += 1;
            continue;
        }
        let prev_blocked =
            start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.');
        if prev_blocked {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        while end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
            end += 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
        }
        let blocked = if end < bytes.len() {
            let next = bytes[end];
            if next.is_ascii_digit() || next == b'.' {
                true
            } else if matches!(next.to_ascii_lowercase(), b'b' | b'k' | b'm' | b't') {
                end + 1 >= bytes.len() || !is_word_byte(bytes[end + 1])
            } else {
                false
            }
        } else {
            false
        };
        if blocked {
            start += 1;
            continue;
        }
        let token = &name[start..end];
        let mut parts: Vec<f64> = Vec::new();
        for piece in token.split('.') {
            match piece.parse::<f64>() {
                Ok(value) => parts.push(value),
                Err(_) => return None,
            }
        }
        return Some(parts);
    }
    None
}

fn compare_versions(left_name: &str, right_name: &str) -> f64 {
    let left = model_version(left_name);
    let right = model_version(right_name);
    match (left, right) {
        (None, None) => 0.0,
        (None, Some(_)) => 1.0,
        (Some(_), None) => -1.0,
        (Some(a), Some(b)) => {
            let span = a.len().max(b.len());
            for index in 0..span {
                let av = a.get(index).copied().unwrap_or(0.0);
                let bv = b.get(index).copied().unwrap_or(0.0);
                let difference = bv - av;
                if difference != 0.0 {
                    return difference;
                }
            }
            0.0
        }
    }
}

fn thinking_order(models: Vec<Value>) -> Vec<Value> {
    let ids: Vec<String> = models
        .iter()
        .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut placed: Vec<String> = Vec::new();
    let mut ordered: Vec<String> = Vec::new();
    for id in &ids {
        if placed.contains(id) {
            continue;
        }
        let thinking = format!("{id},thinking");
        if ids.contains(&thinking) && !placed.contains(&thinking) {
            ordered.push(thinking.clone());
            placed.push(thinking);
        }
        ordered.push(id.clone());
        placed.push(id.clone());
    }
    let mut out = Vec::new();
    for id in ordered {
        if let Some(model) = models
            .iter()
            .rev()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(id.as_str()))
        {
            out.push(model.clone());
        }
    }
    out
}

fn read_models(request: &Value) -> Result<Value, String> {
    let provider = request
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let provider_label = request
        .get("providerLabel")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let name_limit = request
        .get("nameLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let valid_efforts = string_array_field(request, "reasoningEfforts")?;
    let fallbacks = request
        .get("fallbacks")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let servers = request
        .get("servers")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let key_models = request
        .get("keyModels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let recommended = string_array_field(request, "opencodeRecommended").unwrap_or_default();
    let free_ids = string_array_field(request, "opencodeFreeIds").unwrap_or_default();
    let own_order = request
        .get("ownOrder")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let thinking_first = request
        .get("thinkingVariantFirst")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut hidden = std::collections::HashMap::new();
    for server in servers {
        if let Some(model) = server.get("model").and_then(Value::as_str) {
            hidden.insert(
                model.to_string(),
                server
                    .get("hidden")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            );
        }
    }
    let mut models = Vec::new();
    let mut server_ids = std::collections::HashSet::new();
    for server in servers {
        let model = server
            .get("model")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        server_ids.insert(model.to_string());
        models.push(build_server_model(
            server,
            provider,
            provider_label,
            fallbacks,
            &valid_efforts,
            name_limit,
            &hidden,
        )?);
    }
    for key_model in &key_models {
        if let Some(option) = build_key_model(
            key_model,
            provider,
            provider_label,
            fallbacks,
            name_limit,
            &server_ids,
        )? {
            models.push(option);
        }
    }
    if !own_order {
        models.sort_by(|left, right| {
            let left_id = left.get("id").and_then(Value::as_str).unwrap_or("");
            let right_id = right.get("id").and_then(Value::as_str).unwrap_or("");
            let left_name = left.get("name").and_then(Value::as_str).unwrap_or("");
            let right_name = right.get("name").and_then(Value::as_str).unwrap_or("");
            let left_rank = opencode_rank(provider, left_id, left_name, &recommended, &free_ids);
            let right_rank = opencode_rank(provider, right_id, right_name, &recommended, &free_ids);
            let rank_diff = left_rank - right_rank;
            let compared = if rank_diff != 0.0 {
                rank_diff
            } else {
                compare_versions(left_name, right_name)
            };
            compared
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    if thinking_first {
        models = thinking_order(models);
    }
    let payload = serde_json::json!({ "models": models, "listed": servers.len() });
    let mut result = Map::new();
    result.insert("value".to_string(), payload);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "readModels" => read_models(&request),
        "matchesCatalog" => bool_result(request.get("catalog") == Some(bundled_models()?)),
        "bundledModel" => bundled_model(&request),
        "isOlderListing" => {
            let hidden = request.get("hidden").and_then(Value::as_bool);
            let upgrade = request.get("upgrade").and_then(Value::as_str);
            let model = request.get("model").and_then(Value::as_str);
            let listed = request
                .get("listed")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_older_listing(hidden, upgrade, model, listed)?)
        }
        "fallbackModelIndex" => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let model_id = request
                .get("modelId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            let stored = match fallback_index(provider, model_id, entries)? {
                Some(index) => Value::from(index as i64),
                None => Value::Null,
            };
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        "fallbackModelEntry" => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let model_id = request
                .get("modelId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                fallback_entry(provider, model_id, entries)?,
            );
            Ok(Value::Object(result))
        }
        "thinkingVariantId" => {
            let id = request
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(format!("{id},thinking")));
            Ok(Value::Object(result))
        }
        "compareModels" => {
            let rank_left = request
                .get("rankLeft")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let rank_right = request
                .get("rankRight")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let version_compare = request
                .get("versionCompare")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let diff = rank_left - rank_right;
            let mut result = Map::new();
            let chosen = if diff != 0.0 { diff } else { version_compare };
            result.insert("value".to_string(), Value::from(chosen));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_model_catalog_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_model_catalog_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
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

fn fallback_entry(provider: &str, model_id: &str, entries: &[Value]) -> Result<Value, String> {
    for item in entries {
        let Some(map) = item.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let Some(entry_provider) = map.get("provider").and_then(Value::as_str) else {
            return Err("invalidRequest".to_string());
        };
        let Some(entry_id) = map.get("id").and_then(Value::as_str) else {
            return Err("invalidRequest".to_string());
        };
        if entry_provider == provider && entry_id == model_id {
            return Ok(item.clone());
        }
    }
    Ok(Value::Null)
}

fn fallback_index(
    provider: &str,
    model_id: &str,
    entries: &[Value],
) -> Result<Option<usize>, String> {
    for (index, item) in entries.iter().enumerate() {
        let Some(pair) = item.as_array() else {
            return Err("invalidRequest".to_string());
        };
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let Some(entry_provider) = pair[0].as_str() else {
            return Err("invalidRequest".to_string());
        };
        let Some(entry_id) = pair[1].as_str() else {
            return Err("invalidRequest".to_string());
        };
        if entry_provider == provider && entry_id == model_id {
            return Ok(Some(index));
        }
    }
    Ok(None)
}
