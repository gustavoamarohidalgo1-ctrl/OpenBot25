use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, ConfigurationState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

const VALID_EFFORTS: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];
const EFFORT_CATEGORIES: [&str; 1] = ["thought_level"];
const LISTED_EFFORT_ORDER: [&str; 7] = ["minimal", "none", "low", "medium", "high", "xhigh", "max"];
const MODEL_DISCOVERED_DESCRIPTION: &str = "Model discovered from ACP CLI through ACP.";
const CONFIG_CONFLICT_RETRIES: u32 = 2;
const CONFIG_CONFLICT_RETRY_MS: u64 = 250;

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ConfigurationState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        _ => Err(invalid()),
    }
}

fn default_valid_efforts() -> Vec<String> {
    VALID_EFFORTS
        .iter()
        .map(|value| (*value).to_string())
        .collect()
}

fn read_valid_efforts(input: &Map<String, Value>) -> Vec<String> {
    match input.get("validEfforts") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => default_valid_efforts(),
    }
}

fn read_categories(input: &Map<String, Value>) -> Result<Vec<String>, String> {
    match input.get("c") {
        Some(Value::Array(items)) => {
            let mut categories = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(text) => categories.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(categories)
        }
        _ => Err(invalid()),
    }
}

fn is_valid_effort(value: &str) -> bool {
    VALID_EFFORTS.contains(&value)
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|numeric| numeric != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn ac_text(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn am_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch == '\u{feff}' || (ch != '\u{0085}' && ch.is_whitespace()))
}

fn normalize_effort(value: &str, valid: &[String]) -> Option<String> {
    let normalized = value.to_lowercase().replace('-', "_");
    if valid.contains(&normalized) {
        return Some(normalized);
    }
    match normalized.as_str() {
        "off" => Some("none".to_string()),
        "thinking" | "on" => Some("high".to_string()),
        "extra_high" | "very_high" => Some("xhigh".to_string()),
        _ => None,
    }
}

fn wire_entries(values: &[String], valid: &[String]) -> Vec<(String, String)> {
    let mut result: Vec<(String, String)> = Vec::new();
    for value in values {
        let Some(normalized) = normalize_effort(value, valid) else {
            continue;
        };
        match result.iter_mut().find(|(key, _)| key == &normalized) {
            Some(entry) => {
                if entry.1 != normalized && value.to_lowercase() == normalized {
                    entry.1 = value.clone();
                }
            }
            None => result.push((normalized, value.clone())),
        }
    }
    result
}

fn select_values(option: &Map<String, Value>) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(Value::Array(entries)) = option.get("options") {
        for entry in entries {
            match entry.as_object() {
                Some(record) if record.contains_key("options") => {
                    if let Some(Value::Array(group)) = record.get("options") {
                        out.extend(group.iter().cloned());
                    }
                }
                _ => out.push(entry.clone()),
            }
        }
    }
    out
}

fn option_is_effort(option: &Map<String, Value>, categories: &[String], valid: &[String]) -> bool {
    if ac_text(option, "type") != "select" {
        return false;
    }
    let Some(category) = option.get("category").and_then(Value::as_str) else {
        return false;
    };
    if !categories.iter().any(|known| known.as_str() == category) {
        return false;
    }
    category == "thought_level"
        || select_values(option).iter().all(|entry| {
            entry
                .as_object()
                .is_some_and(|record| normalize_effort(&ac_text(record, "value"), valid).is_some())
        })
}

fn listed_effort(effort: &str, listed: &[String]) -> Option<String> {
    if listed.iter().any(|level| level.as_str() == effort) {
        return Some(effort.to_string());
    }
    if effort == "low" {
        for candidate in ["minimal", "none"] {
            if listed.iter().any(|level| level == candidate) {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

fn effort_wire_value(values: &[String], effort: &str, valid: &[String]) -> Option<String> {
    let wire_values = wire_entries(values, valid);
    let listed: Vec<String> = wire_values.iter().map(|(level, _)| level.clone()).collect();
    let level = listed_effort(effort, &listed)?;
    wire_values
        .iter()
        .find(|(known, _)| *known == level)
        .map(|(_, wire)| wire.clone())
}

fn listed_current_model(response: &Value) -> Option<String> {
    let models = response.get("models")?.as_object()?;
    let current = models.get("currentModelId")?.as_str()?;
    let trimmed = current.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[derive(Clone)]
struct Reasoning {
    default_reasoning_effort: String,
    supported_reasoning_efforts: Vec<String>,
    reasoning_effort_configurable: bool,
    reasoning_effort_wire_values: Vec<(String, String)>,
}

fn reasoning_wire_object(entries: &[(String, String)]) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.clone(), Value::String(value.clone()));
    }
    Value::Object(map)
}

fn insert_reasoning_fields(target: &mut Map<String, Value>, reasoning: &Reasoning) {
    target.insert(
        "defaultReasoningEffort".to_string(),
        Value::String(reasoning.default_reasoning_effort.clone()),
    );
    target.insert(
        "supportedReasoningEfforts".to_string(),
        Value::Array(
            reasoning
                .supported_reasoning_efforts
                .iter()
                .map(|level| Value::String(level.clone()))
                .collect(),
        ),
    );
    target.insert(
        "reasoningEffortConfigurable".to_string(),
        Value::Bool(reasoning.reasoning_effort_configurable),
    );
    target.insert(
        "reasoningEffortWireValues".to_string(),
        reasoning_wire_object(&reasoning.reasoning_effort_wire_values),
    );
}

fn reasoning_from_config(options: &[Value], categories: &[String], valid: &[String]) -> Reasoning {
    let thought = options.iter().find_map(|entry| {
        let record = entry.as_object()?;
        if option_is_effort(record, categories, valid) {
            Some(record)
        } else {
            None
        }
    });
    let wire_input: Vec<String> = match thought {
        Some(record) if ac_text(record, "type") == "select" => select_values(record)
            .iter()
            .filter_map(Value::as_object)
            .map(|entry| ac_text(entry, "value"))
            .collect(),
        _ => vec!["medium".to_string()],
    };
    let wire_values = wire_entries(&wire_input, valid);
    let supported: Vec<String> = wire_values.iter().map(|(level, _)| level.clone()).collect();
    let current_effort = match thought {
        Some(record) if ac_text(record, "type") == "select" => {
            normalize_effort(&ac_text(record, "currentValue"), valid)
                .unwrap_or_else(|| "medium".to_string())
        }
        _ => "medium".to_string(),
    };
    let default_effort = if supported.iter().any(|level| level == &current_effort) {
        current_effort
    } else {
        supported
            .first()
            .cloned()
            .unwrap_or_else(|| "medium".to_string())
    };
    let configurable =
        thought.is_some_and(|record| ac_text(record, "type") == "select") && !supported.is_empty();
    let supported_out = if supported.is_empty() {
        vec!["medium".to_string()]
    } else {
        supported
    };
    let wire_out = if wire_values.is_empty() {
        vec![("medium".to_string(), "medium".to_string())]
    } else {
        wire_values
    };
    Reasoning {
        default_reasoning_effort: default_effort,
        supported_reasoning_efforts: supported_out,
        reasoning_effort_configurable: configurable,
        reasoning_effort_wire_values: wire_out,
    }
}

fn available_models(response: &Value, valid: &[String]) -> Vec<Value> {
    let Some(available) = response
        .get("models")
        .and_then(|models| models.get("availableModels"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut seen: HashSet<String> = HashSet::with_capacity(available.len());
    let mut out_models: Vec<Value> = Vec::new();
    for entry in available {
        let Some(item) = entry.as_object() else {
            continue;
        };
        let Some(model_id) = item.get("modelId").and_then(Value::as_str) else {
            continue;
        };
        let id = am_trim(model_id).to_string();
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let metadata = item.get("_meta").and_then(Value::as_object);
        let effort_values: Option<Vec<String>> = metadata
            .and_then(|meta| meta.get("reasoningEfforts"))
            .and_then(Value::as_array)
            .map(|efforts| {
                efforts
                    .iter()
                    .filter_map(Value::as_object)
                    .filter_map(|effort| {
                        effort
                            .get("value")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .collect()
            });
        let wire: Option<Vec<(String, String)>> = effort_values
            .as_ref()
            .map(|values| wire_entries(values, valid));
        let supported: Option<Vec<String>> = wire
            .as_ref()
            .map(|entries| entries.iter().map(|(key, _)| key.clone()).collect());
        let supports = metadata
            .and_then(|meta| meta.get("supportsReasoningEffort"))
            .and_then(Value::as_bool);
        let uses = if supports == Some(false) {
            Some(false)
        } else if supports == Some(true) || supported.as_ref().is_some_and(|list| !list.is_empty())
        {
            Some(true)
        } else {
            None
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .map(am_trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| id.clone());
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(am_trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let default_effort = metadata
            .and_then(|meta| meta.get("reasoningEffort"))
            .and_then(Value::as_str)
            .and_then(|text| normalize_effort(text, valid));
        let supported_out: Option<Vec<String>> = if supports == Some(false) {
            Some(vec!["medium".to_string()])
        } else {
            supported.filter(|list| !list.is_empty())
        };
        let wire_out = wire.map(|entries| reasoning_wire_object(&entries));
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(id));
        out.insert("name".to_string(), Value::String(name));
        out.insert(
            "description".to_string(),
            description.map(Value::String).unwrap_or(Value::Null),
        );
        out.insert(
            "defaultReasoningEffort".to_string(),
            default_effort.map(Value::String).unwrap_or(Value::Null),
        );
        out.insert(
            "supportedReasoningEfforts".to_string(),
            supported_out
                .map(|items| Value::Array(items.into_iter().map(Value::String).collect()))
                .unwrap_or(Value::Null),
        );
        out.insert(
            "reasoningEffortWireValues".to_string(),
            wire_out.unwrap_or(Value::Null),
        );
        out.insert(
            "usesModelReasoningEffort".to_string(),
            uses.map(Value::Bool).unwrap_or(Value::Null),
        );
        out_models.push(Value::Object(out));
    }
    out_models
}

fn merge_models(discovered: &[Value], config_reasoning: &Reasoning) -> Vec<Value> {
    let config_supported: Vec<Value> = config_reasoning
        .supported_reasoning_efforts
        .iter()
        .map(|level| Value::String(level.clone()))
        .collect();
    let config_default = config_reasoning.default_reasoning_effort.clone();
    let config_wire = reasoning_wire_object(&config_reasoning.reasoning_effort_wire_values);
    let config_configurable = config_reasoning.reasoning_effort_configurable;
    let mut out_models = Vec::with_capacity(discovered.len());
    for model_value in discovered {
        let Some(model) = model_value.as_object() else {
            continue;
        };
        let supported_value: Vec<Value> = match model.get("supportedReasoningEfforts") {
            Some(Value::Array(items)) => items.clone(),
            _ => config_supported.clone(),
        };
        let supported_texts: Vec<String> = supported_value
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let model_default = opt_text(model, "defaultReasoningEffort");
        let default_effort = match &model_default {
            Some(text) if supported_texts.contains(text) => text.clone(),
            _ if supported_texts.contains(&config_default) => config_default.clone(),
            _ => supported_texts
                .first()
                .cloned()
                .unwrap_or_else(|| "medium".to_string()),
        };
        let model_wire = model
            .get("reasoningEffortWireValues")
            .cloned()
            .unwrap_or(Value::Null);
        let wire_value = match &model_wire {
            Value::Object(entries) if !entries.is_empty() => model_wire.clone(),
            _ => config_wire.clone(),
        };
        let configurable = match model.get("usesModelReasoningEffort") {
            Some(Value::Bool(flag)) => *flag,
            _ => {
                if model
                    .get("supportedReasoningEfforts")
                    .is_some_and(Value::is_array)
                {
                    true
                } else {
                    config_configurable
                }
            }
        };
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(ac_text(model, "id")));
        out.insert("name".to_string(), Value::String(ac_text(model, "name")));
        out.insert(
            "description".to_string(),
            Value::String(
                opt_text(model, "description")
                    .unwrap_or_else(|| MODEL_DISCOVERED_DESCRIPTION.to_string()),
            ),
        );
        out.insert(
            "defaultReasoningEffort".to_string(),
            Value::String(default_effort),
        );
        out.insert(
            "supportedReasoningEfforts".to_string(),
            Value::Array(supported_value),
        );
        out.insert(
            "reasoningEffortConfigurable".to_string(),
            Value::Bool(configurable),
        );
        out.insert("reasoningEffortWireValues".to_string(), wire_value);
        out.insert(
            "usesModelReasoningEffort".to_string(),
            model
                .get("usesModelReasoningEffort")
                .cloned()
                .unwrap_or(Value::Null),
        );
        out_models.push(Value::Object(out));
    }
    out_models
}

fn models_from_config(options: &[Value], categories: &[String], valid: &[String]) -> Vec<Value> {
    let model = options.iter().find_map(|entry| {
        let record = entry.as_object()?;
        if ac_text(record, "category") == "model" && ac_text(record, "type") == "select" {
            Some(record)
        } else {
            None
        }
    });
    let Some(model) = model else {
        return Vec::new();
    };
    let reasoning = reasoning_from_config(options, categories, valid);
    select_values(model)
        .iter()
        .filter_map(Value::as_object)
        .map(|entry| {
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(ac_text(entry, "value")));
            out.insert("name".to_string(), Value::String(ac_text(entry, "name")));
            let description = entry
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| MODEL_DISCOVERED_DESCRIPTION.to_string());
            out.insert("description".to_string(), Value::String(description));
            insert_reasoning_fields(&mut out, &reasoning);
            out.insert("usesModelReasoningEffort".to_string(), Value::Null);
            Value::Object(out)
        })
        .collect()
}

fn model_ids(option: &Map<String, Value>) -> HashSet<String> {
    select_values(option)
        .iter()
        .filter_map(|entry| {
            entry
                .as_object()
                .and_then(|record| record.get("value"))
                .and_then(Value::as_str)
        })
        .map(str::to_owned)
        .collect()
}

struct ModelSetup {
    models: Vec<Value>,
    current: Option<String>,
    listed: bool,
    grouped: bool,
    without_efforts: bool,
}

fn resolve_session_models<'a>(
    response: &Value,
    options: &'a [Value],
    categories: &[String],
    valid: &[String],
    option: Option<&'a Map<String, Value>>,
) -> ModelSetup {
    let discovered = available_models(response, valid);
    let mut selectors = options
        .iter()
        .filter_map(Value::as_object)
        .filter(|candidate| {
            candidate.get("type").and_then(Value::as_str) == Some("select")
                && candidate.get("category").and_then(Value::as_str) == Some("model")
        });
    let first = selectors.next();
    let single_selector = selectors.next().is_none();
    let has_efforts = discovered.iter().any(|model| {
        model
            .get("supportedReasoningEfforts")
            .is_some_and(|value| !value.is_null())
            || model
                .get("usesModelReasoningEffort")
                .is_some_and(|value| !value.is_null())
    });
    let selector_ids = first.map(model_ids).unwrap_or_default();
    let contains_all = |ids: &HashSet<String>| {
        discovered.iter().all(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ids.contains(id))
        })
    };
    let grouped = first.is_some()
        && single_selector
        && !discovered.is_empty()
        && !has_efforts
        && (selector_ids.len() != discovered.len() || !contains_all(&selector_ids));
    let explicit = option.map(model_ids);
    let without_efforts = !has_efforts
        && (explicit.is_some() || first.is_some())
        && !options.iter().any(|candidate| {
            candidate.get("category").and_then(Value::as_str) == Some("thought_level")
                && candidate.get("type").and_then(Value::as_str) == Some("select")
        })
        && contains_all(explicit.as_ref().unwrap_or(&selector_ids));
    let current = if grouped {
        first
            .and_then(|candidate| candidate.get("currentValue"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    } else {
        response
            .get("models")
            .and_then(|models| models.get("currentModelId"))
            .and_then(Value::as_str)
            .map(am_trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    };
    let listed = !discovered.is_empty() && !grouped;
    let models = if listed {
        let reasoning = reasoning_from_config(options, categories, valid);
        merge_models(&discovered, &reasoning)
    } else {
        models_from_config(options, categories, valid)
    };
    ModelSetup {
        models,
        current,
        listed,
        grouped,
        without_efforts,
    }
}

fn session_models_value(input: &Map<String, Value>) -> Result<Value, String> {
    let valid = read_valid_efforts(input);
    let categories = read_categories(input)?;
    let options = input
        .get("o")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let response = input.get("r").unwrap_or(&Value::Null);
    let option = input.get("opt").and_then(Value::as_object);
    let setup = resolve_session_models(response, options, &categories, &valid, option);
    if setup.grouped && setup.current.is_none() {
        return Err(invalid());
    }
    let mut out = Map::new();
    out.insert("models".to_string(), Value::Array(setup.models));
    out.insert(
        "currentModelId".to_string(),
        setup.current.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("listed".to_string(), Value::Bool(setup.listed));
    out.insert("grouped".to_string(), Value::Bool(setup.grouped));
    out.insert(
        "withoutEfforts".to_string(),
        Value::Bool(setup.without_efforts),
    );
    Ok(Value::Object(out))
}

fn lists_value(options: &[Value], config_id: &str, value: &str) -> bool {
    options.iter().any(|entry| {
        let Some(option) = entry.as_object() else {
            return false;
        };
        ac_text(option, "id") == config_id
            && ac_text(option, "type") == "select"
            && select_values(option).iter().any(|item| {
                item.as_object()
                    .is_some_and(|record| ac_text(record, "value") == value)
            })
    })
}

fn with_current_value(options: &[Value], config_id: &str, value: &Value) -> Vec<Value> {
    options
        .iter()
        .map(|entry| {
            let Some(option) = entry.as_object() else {
                return entry.clone();
            };
            if ac_text(option, "id") != config_id {
                return entry.clone();
            }
            let accepted = if ac_text(option, "type") == "boolean" {
                value.is_boolean()
            } else {
                value.is_string()
            };
            if accepted {
                let mut next = option.clone();
                next.insert("currentValue".to_string(), value.clone());
                Value::Object(next)
            } else {
                entry.clone()
            }
        })
        .collect()
}

fn with_current_value_value(input: &Map<String, Value>) -> Result<Value, String> {
    let options = input
        .get("o")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let config_id = text_field(input, "c")?;
    let value = input.get("v").cloned().unwrap_or(Value::Null);
    Ok(Value::Array(with_current_value(options, config_id, &value)))
}

fn ia_select_values(option: &Map<String, Value>) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(Value::Array(entries)) = option.get("options") {
        for entry in entries {
            match entry
                .as_object()
                .and_then(|record| record.get("options"))
                .and_then(Value::as_array)
            {
                Some(choices) => out.extend(choices.iter().cloned()),
                None => out.push(entry.clone()),
            }
        }
    }
    out
}

fn ia_is_effort(option: &Map<String, Value>, categories: &[String], valid: &[String]) -> bool {
    if option.get("type").and_then(Value::as_str) != Some("select") {
        return false;
    }
    let Some(category) = opt_text(option, "category") else {
        return false;
    };
    if !categories.contains(&category) {
        return false;
    }
    category == "thought_level"
        || ia_select_values(option).iter().all(|entry| {
            entry
                .as_object()
                .and_then(|record| record.get("value"))
                .and_then(Value::as_str)
                .and_then(|value| normalize_effort(value, valid))
                .is_some()
        })
}

fn ia_restricted(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut transformed = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        transformed.push(if ch == '_' || ch == '-' { ' ' } else { ch });
        if ch.is_ascii_lowercase()
            && index + 1 < chars.len()
            && chars[index + 1].is_ascii_uppercase()
        {
            transformed.push(' ');
            transformed.push(chars[index + 1]);
            index += 2;
        } else {
            index += 1;
        }
    }
    let lowered = transformed.to_lowercase();
    let substrings = [
        "permission",
        "approv",
        "access",
        "sandbox",
        "security",
        "credential",
        "password",
        "secret",
        "token",
        "auth",
        "bypass",
        "unrestricted",
        "yolo",
        "trust",
    ];
    if substrings.iter().any(|word| lowered.contains(word)) {
        return true;
    }
    let has_pattern = |head: &str, tail: &str| -> bool {
        let mut search_from = 0usize;
        while let Some(found) = lowered
            .get(search_from..)
            .and_then(|slice| slice.find(head))
        {
            let after_head = search_from + found + head.len();
            if lowered.get(after_head..after_head + tail.len()) == Some(tail) {
                return true;
            }
            if lowered.get(after_head + 1..after_head + 1 + tail.len()) == Some(tail) {
                return true;
            }
            search_from = after_head;
        }
        false
    };
    if has_pattern("api", "key") || has_pattern("auto", "execut") || has_pattern("allow", "all") {
        return true;
    }
    lowered
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .any(|word| word == "mode")
}

fn ia_is_additional(option: &Map<String, Value>, categories: &[String], valid: &[String]) -> bool {
    if ia_is_effort(option, categories, valid) {
        return false;
    }
    let category_lower = opt_text(option, "category").map(|text| text.to_lowercase());
    let id_lower = ac_text(option, "id").to_lowercase();
    for text in category_lower.iter().chain(std::iter::once(&id_lower)) {
        if matches!(text.as_str(), "model" | "thought_level" | "mode") {
            return false;
        }
    }
    let combined = format!(
        "{} {} {} {}",
        ac_text(option, "id"),
        ac_text(option, "name"),
        opt_text(option, "description").unwrap_or_default(),
        category_lower.clone().unwrap_or_default()
    );
    if ia_restricted(&combined) {
        return false;
    }
    if option.get("type").and_then(Value::as_str) == Some("boolean") {
        return true;
    }
    let restricted_choice = |entry: &Map<String, Value>| -> bool {
        ia_restricted(&format!(
            "{} {} {}",
            ac_text(entry, "value"),
            ac_text(entry, "name"),
            opt_text(entry, "description").unwrap_or_default()
        ))
    };
    !ia_select_values(option).iter().any(|entry| {
        entry.as_object().is_some_and(|record| {
            if let Some(choices) = record.get("options").and_then(Value::as_array) {
                ia_restricted(&ac_text(record, "name"))
                    || choices
                        .iter()
                        .filter_map(Value::as_object)
                        .any(restricted_choice)
            } else {
                restricted_choice(record)
            }
        })
    })
}

fn session_settings_value(options: &[Value], categories: &[String], valid: &[String]) -> Value {
    let mut mapped: Vec<Value> = Vec::new();
    for option_value in options {
        let Some(option) = option_value.as_object() else {
            continue;
        };
        if !ia_is_additional(option, categories, valid) {
            continue;
        }
        let mut base = Map::new();
        base.insert(
            "id".to_string(),
            option.get("id").cloned().unwrap_or(Value::Null),
        );
        base.insert(
            "name".to_string(),
            option.get("name").cloned().unwrap_or(Value::Null),
        );
        if let Some(description) = opt_text(option, "description") {
            base.insert("description".to_string(), Value::String(description));
        }
        if let Some(category) = opt_text(option, "category") {
            base.insert("category".to_string(), Value::String(category));
        }
        if option.get("type").and_then(Value::as_str) == Some("boolean") {
            base.insert("type".to_string(), Value::String("boolean".to_string()));
            base.insert(
                "currentValue".to_string(),
                option.get("currentValue").cloned().unwrap_or(Value::Null),
            );
            mapped.push(Value::Object(base));
            continue;
        }
        base.insert("type".to_string(), Value::String("select".to_string()));
        base.insert(
            "currentValue".to_string(),
            option.get("currentValue").cloned().unwrap_or(Value::Null),
        );
        let mut choices_out: Vec<Value> = Vec::new();
        if let Some(entries) = option.get("options").and_then(Value::as_array) {
            for entry in entries {
                let Some(entry_record) = entry.as_object() else {
                    continue;
                };
                let (group, choices): (Option<String>, Vec<Value>) =
                    match entry_record.get("options").and_then(Value::as_array) {
                        Some(inner) => (Some(ac_text(entry_record, "name")), inner.to_vec()),
                        None => (None, vec![entry.clone()]),
                    };
                for choice_value in &choices {
                    let Some(choice) = choice_value.as_object() else {
                        continue;
                    };
                    let mut mapped_choice = Map::new();
                    mapped_choice.insert(
                        "value".to_string(),
                        choice.get("value").cloned().unwrap_or(Value::Null),
                    );
                    mapped_choice.insert(
                        "name".to_string(),
                        choice.get("name").cloned().unwrap_or(Value::Null),
                    );
                    if let Some(description) = opt_text(choice, "description") {
                        mapped_choice.insert("description".to_string(), Value::String(description));
                    }
                    if let Some(group_name) = &group {
                        mapped_choice
                            .insert("group".to_string(), Value::String(group_name.clone()));
                    }
                    choices_out.push(Value::Object(mapped_choice));
                }
            }
        }
        base.insert("options".to_string(), Value::Array(choices_out));
        mapped.push(Value::Object(base));
    }
    let mut out = Map::new();
    out.insert("options".to_string(), Value::Array(mapped));
    Value::Object(out)
}

fn set_prepare(state: &ConfigurationState, input: &Map<String, Value>) -> Result<Value, String> {
    let options = input
        .get("o")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let config_id = text_field(input, "c")?;
    let raw_value = input.get("v").ok_or_else(invalid)?;
    let valid = default_valid_efforts();
    let snapshot = session_settings_value(options, &state.config.effort_categories, &valid);
    let entries = snapshot
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let option = entries
        .iter()
        .filter_map(Value::as_object)
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(config_id));
    let Some(option) = option else {
        return Ok(json!({ "e": "u" }));
    };
    let accepted = if option.get("type").and_then(Value::as_str) == Some("boolean") {
        raw_value.is_boolean()
    } else {
        raw_value.as_str().is_some_and(|text| {
            option
                .get("options")
                .and_then(Value::as_array)
                .is_some_and(|choices| {
                    choices
                        .iter()
                        .filter_map(Value::as_object)
                        .any(|choice| choice.get("value").and_then(Value::as_str) == Some(text))
                })
        })
    };
    if !accepted {
        return Ok(json!({ "e": "i" }));
    }
    Ok(json!({}))
}

struct ConfigSettings {
    effort_categories: Vec<String>,
    process_wide_model: bool,
    sets_config_only_on_change: bool,
    model_config_id: Option<String>,
    model_not_offered_configured: bool,
}

struct KeptProbe {
    connection: u64,
    session_id: String,
}

struct ProbeRun {
    opening: String,
    selected: String,
    models: Vec<Value>,
    probed: Vec<Value>,
    index: usize,
    answered: usize,
    without_efforts: bool,
}

#[derive(Clone)]
struct ThreadConfig {
    config_options: Vec<Value>,
    current_model_id: Option<String>,
    unlisted_overrides: Option<IndexMap<String, String>>,
}

impl ThreadConfig {
    fn from_value(value: &Value) -> Result<Self, String> {
        let record = object(value)?;
        let config_options = match record.get("co") {
            Some(Value::Array(items)) => items.clone(),
            Some(Value::Null) | None => Vec::new(),
            _ => return Err(invalid()),
        };
        let current_model_id = match record.get("cm") {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Null) | None => None,
            _ => return Err(invalid()),
        };
        let unlisted_overrides = match record.get("uo") {
            None | Some(Value::Null) => None,
            Some(Value::Array(entries)) => {
                let mut overrides = IndexMap::new();
                for entry in entries {
                    let Some(pair) = entry.as_array() else {
                        return Err(invalid());
                    };
                    if pair.len() != 2 {
                        return Err(invalid());
                    }
                    let (Some(key), Some(original)) = (pair[0].as_str(), pair[1].as_str()) else {
                        return Err(invalid());
                    };
                    overrides.insert(key.to_string(), original.to_string());
                }
                Some(overrides)
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            config_options,
            current_model_id,
            unlisted_overrides,
        })
    }

    fn to_value(&self) -> Value {
        let overrides = match &self.unlisted_overrides {
            None => Value::Null,
            Some(overrides) => Value::Array(
                overrides
                    .iter()
                    .map(|(key, original)| json!([key, original]))
                    .collect(),
            ),
        };
        let mut out = Map::new();
        out.insert("co".to_string(), Value::Array(self.config_options.clone()));
        out.insert(
            "cm".to_string(),
            self.current_model_id
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        out.insert("uo".to_string(), overrides);
        Value::Object(out)
    }
}

#[derive(Clone)]
enum ConnectionPurpose {
    ModelConfig {
        config_id: String,
        value: String,
        option_present: bool,
    },
    Final {
        option_id: String,
        option_index: usize,
        selected: String,
        category: String,
        value: String,
        not_listed: bool,
        option_identity: bool,
    },
}

#[derive(Clone)]
enum ApplyStage {
    Start,
    RestoreUnlisted {
        entries: Vec<(String, String)>,
        index: usize,
    },
    RequiredConfigs {
        entries: Vec<(String, String)>,
        index: usize,
        selected: String,
        option_id: String,
        option_index: usize,
        category: String,
        value: String,
        not_listed: bool,
        option_identity: bool,
    },
    WaitConnection(ConnectionPurpose),
    AfterModelConfigSet {
        value: String,
    },
    AfterSetModel {
        value: String,
    },
    AfterStep,
    AfterFinalSet {
        option_id: String,
        selected: String,
        category: String,
        value: String,
        not_listed: bool,
    },
}

struct ApplyFlow {
    thread_id: String,
    thread: ThreadConfig,
    models: Vec<Value>,
    require_model: bool,
    entries: Vec<(String, String)>,
    entry_index: usize,
    stage: ApplyStage,
    connection: Option<u64>,
}

enum ApplyCommand {
    Connection,
    SetModel {
        value: String,
    },
    SetModelMeta {
        model_id: String,
        reasoning_effort: String,
    },
    TimedConfigOption {
        config_id: String,
        value: String,
    },
    ModelConfigSet {
        config_id: String,
        value: String,
        option_present: bool,
    },
    FinalSet {
        option_id: String,
        selected: String,
        value: String,
        category: String,
        not_listed: bool,
        process_wide: bool,
        confirm: bool,
    },
}

impl ApplyCommand {
    fn to_value(&self) -> Value {
        let mut out = Map::new();
        match self {
            ApplyCommand::Connection => {
                out.insert("k".to_string(), Value::String("c".to_string()));
            }
            ApplyCommand::SetModel { value } => {
                out.insert("k".to_string(), Value::String("m".to_string()));
                out.insert("v".to_string(), Value::String(value.clone()));
            }
            ApplyCommand::SetModelMeta {
                model_id,
                reasoning_effort,
            } => {
                out.insert("k".to_string(), Value::String("mm".to_string()));
                out.insert("mi".to_string(), Value::String(model_id.clone()));
                out.insert("re".to_string(), Value::String(reasoning_effort.clone()));
            }
            ApplyCommand::TimedConfigOption { config_id, value } => {
                out.insert("k".to_string(), Value::String("t".to_string()));
                out.insert("ci".to_string(), Value::String(config_id.clone()));
                out.insert("v".to_string(), Value::String(value.clone()));
            }
            ApplyCommand::ModelConfigSet {
                config_id,
                value,
                option_present,
            } => {
                out.insert("k".to_string(), Value::String("s".to_string()));
                out.insert("ci".to_string(), Value::String(config_id.clone()));
                out.insert("v".to_string(), Value::String(value.clone()));
                out.insert("op".to_string(), Value::Bool(*option_present));
            }
            ApplyCommand::FinalSet {
                option_id,
                selected,
                value,
                category,
                not_listed,
                process_wide,
                confirm,
            } => {
                out.insert("k".to_string(), Value::String("f".to_string()));
                out.insert("oi".to_string(), Value::String(option_id.clone()));
                out.insert("se".to_string(), Value::String(selected.clone()));
                out.insert("v".to_string(), Value::String(value.clone()));
                out.insert("ca".to_string(), Value::String(category.clone()));
                out.insert("nl".to_string(), Value::Bool(*not_listed));
                out.insert("pw".to_string(), Value::Bool(*process_wide));
                out.insert("cf".to_string(), Value::Bool(*confirm));
            }
        }
        Value::Object(out)
    }
}

enum ApplyError {
    ModelNotOffered(String),
    NativeUnavailable,
}

fn apply_error_value(error: ApplyError) -> Value {
    match error {
        ApplyError::ModelNotOffered(model) => json!({ "k": "m", "m": model }),
        ApplyError::NativeUnavailable => json!({ "k": "n" }),
    }
}

enum ApplyOutcome {
    Done,
    Command(ApplyCommand),
    Error(ApplyError),
}

enum EntryOutcome {
    Next,
    Again,
    Command(ApplyCommand),
    Error(ApplyError),
}

struct ConfigurationState {
    config: ConfigSettings,
    probe: Option<KeptProbe>,
    answered_connection: Option<u64>,
    answered_efforts: IndexMap<String, Reasoning>,
    process_model: Option<(u64, String)>,
    model_sets_in_flight: i64,
    model_sets_overlapped: bool,
    model_set_timed_out_connection: Option<u64>,
    model_config_missing: HashSet<u64>,
    unconfirmed_sets: HashMap<String, HashSet<String>>,
    flows: HashMap<u64, ApplyFlow>,
    next_flow: u64,
    probe_run: Option<ProbeRun>,
}

impl ConfigurationState {
    fn new(config: ConfigSettings) -> Self {
        Self {
            config,
            probe: None,
            answered_connection: None,
            answered_efforts: IndexMap::new(),
            process_model: None,
            model_sets_in_flight: 0,
            model_sets_overlapped: false,
            model_set_timed_out_connection: None,
            model_config_missing: HashSet::new(),
            unconfirmed_sets: HashMap::new(),
            flows: HashMap::new(),
            next_flow: 1,
            probe_run: None,
        }
    }
}

fn create_instance(input: &Map<String, Value>) -> Result<Value, String> {
    let effort_categories = match input.get("ec") {
        Some(Value::Array(items)) => {
            let mut categories = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(text) => categories.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            categories
        }
        _ => EFFORT_CATEGORIES
            .iter()
            .map(|value| (*value).to_string())
            .collect(),
    };
    let config = ConfigSettings {
        effort_categories,
        process_wide_model: input.get("pw").and_then(Value::as_bool).unwrap_or(false),
        sets_config_only_on_change: input.get("sc").and_then(Value::as_bool).unwrap_or(false),
        model_config_id: optional_text(input, "mc")?.map(str::to_owned),
        model_not_offered_configured: input.get("mn").and_then(Value::as_bool).unwrap_or(false),
    };
    let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    instances()?.insert(instance, ConfigurationState::new(config));
    value_result(json!({
        "i": instance,
        "t": CONFIG_CONFLICT_RETRIES,
        "d": CONFIG_CONFLICT_RETRY_MS,
    }))
}

fn probe_begin(
    state: &mut ConfigurationState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let connection = input.get("c").and_then(Value::as_u64).ok_or_else(invalid)?;
    let probe = input.get("p").ok_or_else(invalid)?;
    let probe_record = object(probe)?;
    let config_options = match probe_record.get("configOptions") {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Null) | None => Vec::new(),
        _ => return Err(invalid()),
    };
    let valid = default_valid_efforts();
    let setup = resolve_session_models(
        probe,
        &config_options,
        &state.config.effort_categories,
        &valid,
        None,
    );
    if setup.grouped && setup.current.is_none() {
        return Err(invalid());
    }
    let option = config_options
        .iter()
        .filter_map(Value::as_object)
        .find(|option| {
            option.get("type").and_then(Value::as_str) == Some("select")
                && option.get("category").and_then(Value::as_str) == Some("model")
        });
    let without_efforts = setup.listed && !state.config.process_wide_model && setup.without_efforts;
    if option.is_none() || (setup.listed && !without_efforts) {
        let mut out = Map::new();
        out.insert("m".to_string(), Value::String("s".to_string()));
        out.insert("ms".to_string(), Value::Array(setup.models));
        return Ok(Value::Object(out));
    }
    let option = option.ok_or_else(invalid)?;
    let option_id = ac_text(option, "id");
    let opening = if setup.grouped {
        listed_current_model(probe)
            .or_else(|| {
                option
                    .get("currentValue")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    } else {
        option
            .get("currentValue")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_default()
    };
    let ids: Vec<Value> = setup
        .models
        .iter()
        .map(|model| {
            Value::String(
                model
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect();
    if state.answered_connection != Some(connection) {
        state.answered_connection = Some(connection);
        state.answered_efforts.clear();
    }
    state.process_model = None;
    state.probe_run = Some(ProbeRun {
        opening: opening.clone(),
        selected: opening.clone(),
        models: setup.models,
        probed: Vec::new(),
        index: 0,
        answered: 0,
        without_efforts,
    });
    let mut out = Map::new();
    out.insert("m".to_string(), Value::String("p".to_string()));
    out.insert("oi".to_string(), Value::String(option_id));
    out.insert("on".to_string(), Value::String(opening));
    out.insert("ids".to_string(), Value::Array(ids));
    Ok(Value::Object(out))
}

fn probe_step(state: &mut ConfigurationState, input: &Map<String, Value>) -> Result<Value, String> {
    let response_value = input.get("r").cloned().unwrap_or(Value::Null);
    let response_options: Option<Vec<Value>> = if response_value.is_null() {
        None
    } else {
        Some(response_value.as_array().ok_or_else(invalid)?.clone())
    };
    let categories = state.config.effort_categories.clone();
    let valid = default_valid_efforts();
    let mut run = state.probe_run.take().ok_or_else(invalid)?;
    if run.index >= run.models.len() {
        state.probe_run = Some(run);
        return Err(invalid());
    }
    let model = run.models[run.index].clone();
    run.index += 1;
    let id = model
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let has_response = response_options.is_some();
    if has_response {
        run.selected = id.clone();
        run.answered += 1;
    }
    let efforts = if let Some(options) = response_options {
        let reasoning = reasoning_from_config(&options, &categories, &valid);
        state.answered_efforts.insert(id.clone(), reasoning.clone());
        Some(reasoning)
    } else {
        state.answered_efforts.get(&id).cloned()
    };
    let Some(model_record) = model.as_object() else {
        state.probe_run = Some(run);
        return Err(invalid());
    };
    let probed = match efforts {
        Some(reasoning) => {
            let mut merged = model_record.clone();
            insert_reasoning_fields(&mut merged, &reasoning);
            Value::Object(merged)
        }
        None => {
            if run.without_efforts {
                model.clone()
            } else {
                let mut merged = model_record.clone();
                merged.insert("reasoningEffortConfigurable".to_string(), Value::Bool(true));
                Value::Object(merged)
            }
        }
    };
    run.probed.push(probed);
    state.probe_run = Some(run);
    Ok(Value::Null)
}

fn probe_finish(state: &mut ConfigurationState) -> Result<Value, String> {
    let run = state.probe_run.take().ok_or_else(invalid)?;
    state.process_model = None;
    let without_effort = run
        .probed
        .iter()
        .filter(|model| {
            !model
                .get("reasoningEffortConfigurable")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .count();
    let mut out = Map::new();
    out.insert("ms".to_string(), Value::Array(run.probed));
    out.insert("a".to_string(), Value::from(run.answered));
    out.insert("w".to_string(), Value::from(without_effort));
    out.insert("n".to_string(), Value::Bool(run.selected != run.opening));
    out.insert("on".to_string(), Value::String(run.opening));
    Ok(Value::Object(out))
}

fn process_entry(
    state: &mut ConfigurationState,
    flow: &mut ApplyFlow,
) -> Result<EntryOutcome, String> {
    if flow.entry_index >= flow.entries.len() {
        return Ok(EntryOutcome::Next);
    }
    let (category, value) = flow.entries[flow.entry_index].clone();
    let valid = default_valid_efforts();
    let categories = state.config.effort_categories.clone();
    if category == "thought_level"
        && let Some(current_id) = flow.thread.current_model_id.clone()
        && let Some(current_model) = flow
            .models
            .iter()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(current_id.as_str()))
            .cloned()
    {
        let uses_present = match current_model.get("usesModelReasoningEffort") {
            None => true,
            Some(Value::Null) => false,
            Some(_) => true,
        };
        if uses_present {
            let supported: Vec<String> = current_model
                .get("supportedReasoningEfforts")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let listed_values: Vec<String> = LISTED_EFFORT_ORDER
                .iter()
                .chain(
                    VALID_EFFORTS
                        .iter()
                        .filter(|level| !LISTED_EFFORT_ORDER.contains(level)),
                )
                .filter(|level| supported.iter().any(|entry| entry.as_str() == **level))
                .map(|level| (*level).to_string())
                .collect();
            let Some(effort) = listed_effort(&value, &listed_values) else {
                return Ok(EntryOutcome::Error(ApplyError::NativeUnavailable));
            };
            if current_model
                .get("usesModelReasoningEffort")
                .and_then(Value::as_bool)
                == Some(true)
            {
                let wire = current_model
                    .get("reasoningEffortWireValues")
                    .and_then(Value::as_object)
                    .and_then(|map| map.get(&effort))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| effort.clone());
                flow.stage = ApplyStage::AfterStep;
                return Ok(EntryOutcome::Command(ApplyCommand::SetModelMeta {
                    model_id: current_id,
                    reasoning_effort: wire,
                }));
            }
            return Ok(EntryOutcome::Next);
        }
    }
    let unlisted_value: Option<Value> = if category == "model" {
        flow.models
            .iter()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(value.as_str()))
            .and_then(|model| model.get("unlisted"))
            .filter(|unlisted| is_truthy(unlisted))
            .cloned()
    } else {
        None
    };
    if category == "model" && unlisted_value.is_none() && flow.thread.unlisted_overrides.is_some() {
        let entries: Vec<(String, String)> = flow
            .thread
            .unlisted_overrides
            .as_ref()
            .map(|overrides| {
                overrides
                    .iter()
                    .map(|(key, original)| (key.clone(), original.clone()))
                    .collect()
            })
            .unwrap_or_default();
        flow.stage = ApplyStage::RestoreUnlisted { entries, index: 0 };
        return Ok(EntryOutcome::Again);
    }
    let unlisted_config: Vec<(String, String)> = if let Some(unlisted) = &unlisted_value {
        unlisted
            .get("config")
            .and_then(Value::as_object)
            .map(|config| {
                config
                    .iter()
                    .filter_map(|(key, config_value)| {
                        config_value
                            .as_str()
                            .map(|text| (key.clone(), text.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let filtered: Vec<(usize, Map<String, Value>)> = flow
        .thread
        .config_options
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let option = candidate.as_object()?;
            let included = if category == "thought_level" {
                option_is_effort(option, &categories, &valid)
            } else {
                ac_text(option, "category") == category && ac_text(option, "type") == "select"
            };
            if included {
                Some((index, option.clone()))
            } else {
                None
            }
        })
        .collect();
    let mut selected_option: Option<(usize, Map<String, Value>)> = None;
    if category == "model" {
        selected_option = filtered
            .iter()
            .find(|(_, option)| {
                select_values(option)
                    .iter()
                    .any(|entry| entry.get("value").and_then(Value::as_str) == Some(value.as_str()))
            })
            .cloned();
    }
    if selected_option.is_none() && unlisted_value.is_some() {
        selected_option = filtered
            .iter()
            .find(|(_, option)| option.get("id").and_then(Value::as_str) == Some("model"))
            .cloned();
    }
    if selected_option.is_none() {
        selected_option = filtered.first().cloned();
    }
    let option_index = selected_option.as_ref().map(|(index, _)| *index);
    let option = selected_option.map(|(_, option)| option);
    let model_config_id = if category == "model" {
        state.config.model_config_id.clone()
    } else {
        None
    };
    if let Some(configured_id) = model_config_id {
        let config_id = option
            .as_ref()
            .and_then(|entry| entry.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or(configured_id);
        let same_current = match option.as_ref().and_then(|entry| entry.get("currentValue")) {
            Some(Value::String(current)) => current == &value,
            Some(current) if !current.is_null() => false,
            _ => flow.thread.current_model_id.as_deref() == Some(value.as_str()),
        };
        if !same_current {
            flow.stage = ApplyStage::WaitConnection(ConnectionPurpose::ModelConfig {
                config_id,
                value: value.clone(),
                option_present: option.is_some(),
            });
            return Ok(EntryOutcome::Command(ApplyCommand::Connection));
        }
        flow.thread.current_model_id = Some(value);
        return Ok(EntryOutcome::Next);
    }
    let Some(option) = option else {
        if category == "model" && flow.thread.current_model_id.as_deref() != Some(value.as_str()) {
            state.process_model = None;
            flow.stage = ApplyStage::AfterSetModel {
                value: value.clone(),
            };
            return Ok(EntryOutcome::Command(ApplyCommand::SetModel { value }));
        }
        return Ok(EntryOutcome::Next);
    };
    let option_index = option_index.ok_or_else(invalid)?;
    let option_id = option
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let values = select_values(&option);
    let wanted: Option<String> = if category == "thought_level" {
        let value_texts: Vec<String> = values
            .iter()
            .filter_map(|entry| {
                entry
                    .get("value")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .collect();
        match effort_wire_value(&value_texts, &value, &valid) {
            Some(wire) => Some(wire),
            None => return Ok(EntryOutcome::Error(ApplyError::NativeUnavailable)),
        }
    } else {
        Some(value.clone())
    };
    let listed = wanted.as_ref().is_some_and(|wanted_value| {
        values.iter().any(|candidate| {
            candidate.get("value").and_then(Value::as_str) == Some(wanted_value.as_str())
        })
    });
    let offered = if listed {
        wanted.clone()
    } else if unlisted_value.is_some() && option_id == "model" {
        Some(value.clone())
    } else {
        None
    };
    let not_listed = offered.is_none()
        && category == "model"
        && flow.require_model
        && !values.iter().any(|candidate| {
            let Some(candidate_value) = candidate.get("value").and_then(Value::as_str) else {
                return false;
            };
            let prefix = format!("{candidate_value}-");
            value.strip_prefix(&prefix).is_some_and(is_valid_effort)
        });
    if not_listed && !state.config.model_not_offered_configured {
        return Ok(EntryOutcome::Error(ApplyError::ModelNotOffered(value)));
    }
    let selected = match offered {
        Some(selected) => selected,
        None => {
            if not_listed {
                value.clone()
            } else {
                return Ok(EntryOutcome::Next);
            }
        }
    };
    let option_current = option.get("currentValue").and_then(Value::as_str);
    let unconfirmed = state
        .unconfirmed_sets
        .get(&flow.thread_id)
        .is_some_and(|ids| ids.contains(&option_id));
    if state.config.sets_config_only_on_change
        && listed
        && option_current == Some(selected.as_str())
        && !unconfirmed
    {
        if category == "model" {
            flow.thread.current_model_id = Some(selected);
        }
        return Ok(EntryOutcome::Next);
    }
    let required_entries: Vec<(String, String)> = if listed { Vec::new() } else { unlisted_config };
    if !required_entries.is_empty() {
        flow.stage = ApplyStage::RequiredConfigs {
            entries: required_entries,
            index: 0,
            selected,
            option_id,
            option_index,
            category,
            value,
            not_listed,
            option_identity: true,
        };
        return Ok(EntryOutcome::Again);
    }
    flow.stage = ApplyStage::WaitConnection(ConnectionPurpose::Final {
        option_id,
        option_index,
        selected,
        category,
        value,
        not_listed,
        option_identity: true,
    });
    Ok(EntryOutcome::Command(ApplyCommand::Connection))
}

fn step_flow(state: &mut ConfigurationState, flow: &mut ApplyFlow) -> Result<ApplyOutcome, String> {
    loop {
        match flow.stage.clone() {
            ApplyStage::Start => {
                if flow.entry_index >= flow.entries.len() {
                    return Ok(ApplyOutcome::Done);
                }
                match process_entry(state, flow)? {
                    EntryOutcome::Next => {
                        flow.entry_index += 1;
                        flow.stage = ApplyStage::Start;
                    }
                    EntryOutcome::Again => {}
                    EntryOutcome::Command(command) => return Ok(ApplyOutcome::Command(command)),
                    EntryOutcome::Error(error) => return Ok(ApplyOutcome::Error(error)),
                }
            }
            ApplyStage::RestoreUnlisted { entries, index } => {
                if index >= entries.len() {
                    flow.thread.unlisted_overrides = None;
                    flow.stage = ApplyStage::Start;
                    continue;
                }
                let (config_id, value) = entries[index].clone();
                flow.stage = ApplyStage::RestoreUnlisted { entries, index };
                return Ok(ApplyOutcome::Command(ApplyCommand::TimedConfigOption {
                    config_id,
                    value,
                }));
            }
            ApplyStage::RequiredConfigs {
                entries,
                index,
                selected,
                option_id,
                option_index,
                category,
                value,
                not_listed,
                option_identity,
            } => {
                let mut cursor = index;
                while cursor < entries.len() {
                    let (config_id, config_value) = entries[cursor].clone();
                    let required = flow
                        .thread
                        .config_options
                        .iter()
                        .filter_map(Value::as_object)
                        .find(|candidate| ac_text(candidate, "id") == config_id)
                        .cloned();
                    let current_matches = required
                        .as_ref()
                        .and_then(|candidate| candidate.get("currentValue"))
                        .and_then(Value::as_str)
                        == Some(config_value.as_str());
                    let needed = required.as_ref().is_some_and(|candidate| {
                        ac_text(candidate, "type") == "select" && !current_matches
                    });
                    if !needed {
                        cursor += 1;
                        continue;
                    }
                    let original = required
                        .as_ref()
                        .and_then(|candidate| candidate.get("currentValue"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let overrides = flow
                        .thread
                        .unlisted_overrides
                        .get_or_insert_with(IndexMap::new);
                    if !overrides.contains_key(&config_id) {
                        overrides.insert(config_id.clone(), original);
                    }
                    flow.stage = ApplyStage::RequiredConfigs {
                        entries,
                        index: cursor,
                        selected,
                        option_id,
                        option_index,
                        category,
                        value,
                        not_listed,
                        option_identity,
                    };
                    return Ok(ApplyOutcome::Command(ApplyCommand::TimedConfigOption {
                        config_id,
                        value: config_value,
                    }));
                }
                flow.stage = ApplyStage::WaitConnection(ConnectionPurpose::Final {
                    option_id,
                    option_index,
                    selected,
                    category,
                    value,
                    not_listed,
                    option_identity,
                });
                return Ok(ApplyOutcome::Command(ApplyCommand::Connection));
            }
            _ => return Err(invalid()),
        }
    }
}

fn finish_apply_response(
    state: &mut ConfigurationState,
    flow_id: u64,
    flow: ApplyFlow,
    outcome: Result<ApplyOutcome, String>,
) -> Result<Value, String> {
    let outcome = outcome?;
    let mut out = Map::new();
    out.insert("f".to_string(), Value::from(flow_id));
    out.insert("s".to_string(), flow.thread.to_value());
    match outcome {
        ApplyOutcome::Done => {
            out.insert("o".to_string(), Value::String("d".to_string()));
        }
        ApplyOutcome::Command(command) => {
            out.insert("o".to_string(), Value::String("c".to_string()));
            out.insert("c".to_string(), command.to_value());
            state.flows.insert(flow_id, flow);
        }
        ApplyOutcome::Error(error) => {
            out.insert("o".to_string(), Value::String("e".to_string()));
            out.insert("e".to_string(), apply_error_value(error));
        }
    }
    Ok(Value::Object(out))
}

fn apply_begin(
    state: &mut ConfigurationState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let thread_value = input.get("t").ok_or_else(invalid)?;
    let thread_record = object(thread_value)?;
    let thread_id = text_field(thread_record, "id")?.to_string();
    let thread = ThreadConfig::from_value(thread_value)?;
    let models = match input.get("ms") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let require_model = input.get("rq").and_then(Value::as_bool).unwrap_or(false);
    let mut entries = Vec::new();
    if let Some(model) = optional_text(input, "m")?
        && !model.is_empty()
    {
        entries.push(("model".to_string(), model.to_string()));
    }
    if let Some(effort) = optional_text(input, "e")?
        && !effort.is_empty()
    {
        entries.push(("thought_level".to_string(), effort.to_string()));
    }
    let flow_id = state.next_flow;
    state.next_flow += 1;
    let mut flow = ApplyFlow {
        thread_id,
        thread,
        models,
        require_model,
        entries,
        entry_index: 0,
        stage: ApplyStage::Start,
        connection: None,
    };
    let outcome = step_flow(state, &mut flow);
    finish_apply_response(state, flow_id, flow, outcome)
}

fn apply_drop(state: &mut ConfigurationState, input: &Map<String, Value>) -> Result<Value, String> {
    let flow_id = input.get("f").and_then(Value::as_u64).ok_or_else(invalid)?;
    let state_value = state
        .flows
        .remove(&flow_id)
        .map(|flow| flow.thread.to_value())
        .unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("s".to_string(), state_value);
    Ok(Value::Object(out))
}

fn apply_result(
    state: &mut ConfigurationState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let flow_id = input.get("f").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut flow = state.flows.remove(&flow_id).ok_or_else(invalid)?;
    let kind = text_field(input, "k")?;
    let outcome = match kind {
        "c" => {
            let token = input.get("c").and_then(Value::as_u64).ok_or_else(invalid)?;
            flow.connection = Some(token);
            let stage = std::mem::replace(&mut flow.stage, ApplyStage::Start);
            match stage {
                ApplyStage::WaitConnection(ConnectionPurpose::ModelConfig {
                    config_id,
                    value,
                    option_present,
                }) => {
                    if state.model_config_missing.contains(&token) {
                        state.process_model = None;
                        flow.stage = ApplyStage::AfterSetModel {
                            value: value.clone(),
                        };
                        Ok(ApplyOutcome::Command(ApplyCommand::SetModel { value }))
                    } else {
                        flow.stage = ApplyStage::AfterModelConfigSet {
                            value: value.clone(),
                        };
                        Ok(ApplyOutcome::Command(ApplyCommand::ModelConfigSet {
                            config_id,
                            value,
                            option_present,
                        }))
                    }
                }
                ApplyStage::WaitConnection(ConnectionPurpose::Final {
                    option_id,
                    option_index,
                    selected,
                    category,
                    value,
                    not_listed,
                    option_identity,
                }) => {
                    let process_wide = category == "model" && state.config.process_wide_model;
                    let cached = state
                        .process_model
                        .as_ref()
                        .is_some_and(|(connection, value)| {
                            *connection == token && value == &selected
                        });
                    if process_wide && cached {
                        flow.thread.current_model_id = Some(selected.clone());
                        if option_identity
                            && let Some(entry) = flow
                                .thread
                                .config_options
                                .get_mut(option_index)
                                .and_then(Value::as_object_mut)
                        {
                            entry.insert("currentValue".to_string(), Value::String(selected));
                        }
                        flow.entry_index += 1;
                        flow.stage = ApplyStage::Start;
                        step_flow(state, &mut flow)
                    } else {
                        if process_wide {
                            state.process_model = None;
                            if state.model_sets_in_flight > 0 {
                                state.model_sets_overlapped = true;
                            }
                            state.model_sets_in_flight += 1;
                        }
                        flow.stage = ApplyStage::AfterFinalSet {
                            option_id: option_id.clone(),
                            selected: selected.clone(),
                            category: category.clone(),
                            value: value.clone(),
                            not_listed,
                        };
                        Ok(ApplyOutcome::Command(ApplyCommand::FinalSet {
                            option_id,
                            selected,
                            value,
                            category,
                            not_listed,
                            process_wide,
                            confirm: !process_wide && state.config.sets_config_only_on_change,
                        }))
                    }
                }
                _ => Err(invalid()),
            }
        }
        "t" => {
            let options = input
                .get("co")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(invalid)?;
            flow.thread.config_options = options;
            let stage = std::mem::replace(&mut flow.stage, ApplyStage::Start);
            match stage {
                ApplyStage::RestoreUnlisted { entries, index } => {
                    flow.stage = ApplyStage::RestoreUnlisted {
                        entries,
                        index: index + 1,
                    };
                    step_flow(state, &mut flow)
                }
                ApplyStage::RequiredConfigs {
                    entries,
                    index,
                    selected,
                    option_id,
                    option_index,
                    category,
                    value,
                    not_listed,
                    ..
                } => {
                    flow.stage = ApplyStage::RequiredConfigs {
                        entries,
                        index: index + 1,
                        selected,
                        option_id,
                        option_index,
                        category,
                        value,
                        not_listed,
                        option_identity: false,
                    };
                    step_flow(state, &mut flow)
                }
                _ => Err(invalid()),
            }
        }
        "s" => {
            let stage = std::mem::replace(&mut flow.stage, ApplyStage::Start);
            let ApplyStage::AfterModelConfigSet { value } = stage else {
                return Err(invalid());
            };
            let response = input.get("co").cloned().unwrap_or(Value::Null);
            if response.is_null() {
                let token = flow.connection.ok_or_else(invalid)?;
                state.model_config_missing.insert(token);
                state.process_model = None;
                flow.stage = ApplyStage::AfterSetModel {
                    value: value.clone(),
                };
                Ok(ApplyOutcome::Command(ApplyCommand::SetModel { value }))
            } else {
                let options = response.as_array().cloned().ok_or_else(invalid)?;
                flow.thread.config_options = options;
                flow.thread.current_model_id = Some(value);
                flow.entry_index += 1;
                flow.stage = ApplyStage::Start;
                step_flow(state, &mut flow)
            }
        }
        "d" => {
            let stage = std::mem::replace(&mut flow.stage, ApplyStage::Start);
            match stage {
                ApplyStage::AfterSetModel { value } => {
                    flow.thread.current_model_id = Some(value);
                }
                ApplyStage::AfterStep => {}
                _ => return Err(invalid()),
            }
            flow.entry_index += 1;
            flow.stage = ApplyStage::Start;
            step_flow(state, &mut flow)
        }
        "f" => {
            let stage = std::mem::replace(&mut flow.stage, ApplyStage::Start);
            let ApplyStage::AfterFinalSet {
                option_id,
                selected,
                category,
                value,
                not_listed,
            } = stage
            else {
                return Err(invalid());
            };
            let options = input
                .get("co")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(invalid)?;
            flow.thread.config_options = options;
            let lists = lists_value(&flow.thread.config_options, &option_id, &selected);
            if not_listed && !lists {
                Ok(ApplyOutcome::Error(ApplyError::ModelNotOffered(value)))
            } else {
                if category == "model" {
                    flow.thread.current_model_id = Some(selected);
                }
                flow.entry_index += 1;
                flow.stage = ApplyStage::Start;
                step_flow(state, &mut flow)
            }
        }
        _ => Err(invalid()),
    };
    finish_apply_response(state, flow_id, flow, outcome)
}

fn apply_event(
    state: &mut ConfigurationState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let flow_id = input.get("f").and_then(Value::as_u64).ok_or_else(invalid)?;
    let event = text_field(input, "e")?;
    match event {
        "ps" => {
            let (connection, selected) = {
                let flow = state.flows.get(&flow_id).ok_or_else(invalid)?;
                let connection = flow.connection.ok_or_else(invalid)?;
                let selected = match &flow.stage {
                    ApplyStage::AfterFinalSet { selected, .. } => selected.clone(),
                    _ => return Err(invalid()),
                };
                (connection, selected)
            };
            if !state.model_sets_overlapped
                && state.model_set_timed_out_connection != Some(connection)
            {
                state.process_model = Some((connection, selected));
            }
        }
        "pt" => {
            let connection = state
                .flows
                .get(&flow_id)
                .ok_or_else(invalid)?
                .connection
                .ok_or_else(invalid)?;
            state.model_set_timed_out_connection = Some(connection);
        }
        "pe" => {
            if !state.flows.contains_key(&flow_id) {
                return Err(invalid());
            }
            state.model_sets_in_flight -= 1;
            if state.model_sets_in_flight == 0 {
                state.model_sets_overlapped = false;
            }
        }
        "se" => {
            let thread_id = state
                .flows
                .get(&flow_id)
                .ok_or_else(invalid)?
                .thread_id
                .clone();
            let ok = input
                .get("o")
                .and_then(Value::as_bool)
                .ok_or_else(invalid)?;
            if state.config.sets_config_only_on_change {
                let config_id = text_field(input, "c")?.to_string();
                let ids = state.unconfirmed_sets.entry(thread_id).or_default();
                if ok {
                    ids.remove(&config_id);
                } else {
                    ids.insert(config_id);
                }
            }
        }
        _ => return Err(invalid()),
    }
    Ok(Value::Null)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "acpConfigurationFlow.create" {
        return create_instance(input);
    }
    if op == "acpConfigurationFlow.drop" {
        let instance = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    if op == "acpConfigurationFlow.sessionModels" {
        return value_result(session_models_value(input)?);
    }
    if op == "acpConfigurationFlow.withCurrentValue" {
        return value_result(with_current_value_value(input)?);
    }
    let instance = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "acpConfigurationFlow.sessionSettings" => {
            let options = input
                .get("o")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let valid = default_valid_efforts();
            session_settings_value(options, &state.config.effort_categories, &valid)
        }
        "acpConfigurationFlow.setPrepare" => set_prepare(state, input)?,
        "acpConfigurationFlow.probeKept" => {
            let connection = input.get("c").and_then(Value::as_u64).ok_or_else(invalid)?;
            state
                .probe
                .as_ref()
                .filter(|probe| probe.connection == connection)
                .map(|probe| Value::String(probe.session_id.clone()))
                .unwrap_or(Value::Null)
        }
        "acpConfigurationFlow.probeTake" => state
            .probe
            .take()
            .map(|probe| Value::String(probe.session_id))
            .unwrap_or(Value::Null),
        "acpConfigurationFlow.probeSet" => {
            let connection = input.get("c").and_then(Value::as_u64).ok_or_else(invalid)?;
            let session_id = text_field(input, "s")?.to_string();
            let previous = state
                .probe
                .as_ref()
                .filter(|probe| probe.session_id != session_id)
                .map(|probe| probe.session_id.clone());
            state.probe = Some(KeptProbe {
                connection,
                session_id,
            });
            previous.map(Value::String).unwrap_or(Value::Null)
        }
        "acpConfigurationFlow.probeBegin" => probe_begin(state, input)?,
        "acpConfigurationFlow.probeStep" => probe_step(state, input)?,
        "acpConfigurationFlow.probeFinish" => probe_finish(state)?,
        "acpConfigurationFlow.applyBegin" => apply_begin(state, input)?,
        "acpConfigurationFlow.applyResult" => apply_result(state, input)?,
        "acpConfigurationFlow.applyDrop" => apply_drop(state, input)?,
        "acpConfigurationFlow.applyEvent" => apply_event(state, input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
