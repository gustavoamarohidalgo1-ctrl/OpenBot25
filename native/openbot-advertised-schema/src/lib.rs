use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const MERGEABLE_KEYS: [&str; 4] = ["type", "properties", "required", "additionalProperties"];
const VALIDATION_KEYS: [&str; 13] = [
    "pattern",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minProperties",
    "maxProperties",
];
const SCHEMA_MAPS: [&str; 4] = ["properties", "patternProperties", "definitions", "$defs"];
const VALUE_KEYS: [&str; 4] = ["const", "enum", "default", "examples"];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_bare_any_of(value: &Value) -> bool {
    match value {
        Value::Object(record) => {
            record.len() == 1 && matches!(record.get("anyOf"), Some(Value::Array(_)))
        }
        _ => false,
    }
}

fn is_object_branch(value: &Value) -> bool {
    let Value::Object(record) = value else { return false };
    record.get("type") == Some(&Value::String("object".to_string()))
        && matches!(record.get("properties"), Some(Value::Object(_)))
        && record.keys().all(|key| MERGEABLE_KEYS.contains(&key.as_str()))
}

fn canonical_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => if *flag { "true".to_string() } else { "false".to_string() },
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                integer.to_string()
            } else if let Some(integer) = number.as_u64() {
                integer.to_string()
            } else if let Some(real) = number.as_f64() {
                if real.fract() == 0.0 && real.abs() <= 9_007_199_254_740_991.0 {
                    format!("{}", real as i64)
                } else {
                    serde_json::to_string(&real).unwrap_or_default()
                }
            } else {
                number.to_string()
            }
        }
        Value::String(text) => serde_json::to_string(text).unwrap_or_default(),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical_text).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(record) => {
            let parts: Vec<String> = record
                .iter()
                .map(|(key, item)| format!("{}:{}", serde_json::to_string(key).unwrap_or_default(), canonical_text(item)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

fn unit_length(value: &Value) -> usize {
    canonical_text(value).encode_utf16().count()
}

fn tag_value(property: Option<&Value>) -> Option<String> {
    let record = property.and_then(|value| match value {
        Value::Object(record) => Option::Some(record),
        _ => None,
    })?;
    if let Some(Value::String(text)) = record.get("const") {
        return Option::Some(text.clone());
    }
    match record.get("enum") {
        Some(Value::Array(items)) if items.len() == 1 => match &items[0] {
            Value::String(text) => Option::Some(text.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn required_of(object: &Map<String, Value>) -> Vec<String> {
    match object.get("required") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Option::Some(text.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn merge_tagged_objects(branches: &[Value]) -> Option<Map<String, Value>> {
    let objects: Vec<&Map<String, Value>> = branches
        .iter()
        .filter(|branch| is_object_branch(branch))
        .filter_map(|branch| match branch {
            Value::Object(record) => Option::Some(record),
            _ => None,
        })
        .collect();
    let first = objects.first()?;
    if objects.len() < 2 || objects.len() != branches.len() {
        return None;
    }
    let Some(Value::Object(first_properties)) = first.get("properties") else { return None };
    let mut tag: Option<String> = None;
    for key in first_properties.keys() {
        let values: Vec<Option<String>> = objects
            .iter()
            .map(|object| {
                let properties = match object.get("properties") {
                    Some(Value::Object(properties)) => properties,
                    _ => return None,
                };
                tag_value(properties.get(key))
            })
            .collect();
        if values.iter().all(Option::is_some) {
            let texts: Vec<&String> = values.iter().filter_map(Option::as_ref).collect();
            let mut distinct = texts.clone();
            distinct.sort();
            distinct.dedup();
            if distinct.len() == texts.len() {
                tag = Option::Some(key.clone());
                break;
            }
        }
    }
    let tag = tag?;
    let mut properties = Map::new();
    let tag_values: Vec<Value> = objects
        .iter()
        .map(|object| {
            let object_properties = match object.get("properties") {
                Some(Value::Object(properties)) => properties,
                _ => return Value::String(String::new()),
            };
            Value::String(tag_value(object_properties.get(&tag)).unwrap_or_default())
        })
        .collect();
    let mut tag_schema = Map::new();
    tag_schema.insert("type".to_string(), Value::String("string".to_string()));
    tag_schema.insert("enum".to_string(), Value::Array(tag_values));
    properties.insert(tag.clone(), Value::Object(tag_schema));
    for object in &objects {
        let Some(Value::Object(object_properties)) = object.get("properties") else { continue };
        for (name, property) in object_properties {
            if name == &tag {
                continue;
            }
            let Some(seen) = properties.get(name).cloned() else {
                properties.insert(name.clone(), property.clone());
                continue;
            };
            let options: Vec<Value> = if is_bare_any_of(&seen) {
                match &seen {
                    Value::Object(record) => match record.get("anyOf") {
                        Some(Value::Array(items)) => items.clone(),
                        _ => vec![seen.clone()],
                    },
                    _ => vec![seen.clone()],
                }
            } else {
                vec![seen.clone()]
            };
            let text = canonical_text(property);
            if !options.iter().any(|option| canonical_text(option) == text) {
                let mut merged_options = options;
                merged_options.push(property.clone());
                let mut wrapper = Map::new();
                wrapper.insert("anyOf".to_string(), Value::Array(merged_options));
                properties.insert(name.clone(), Value::Object(wrapper));
            }
        }
    }
    let first_required = required_of(first);
    let required: Vec<Value> = first_required
        .iter()
        .filter(|name| **name != tag && objects.iter().all(|object| required_of(object).contains(name)))
        .map(|name| Value::String((*name).clone()))
        .collect();
    let mut result = Map::new();
    result.insert("type".to_string(), Value::String("object".to_string()));
    result.insert("properties".to_string(), Value::Object(properties));
    let mut required_values = vec![Value::String(tag)];
    required_values.extend(required);
    result.insert("required".to_string(), Value::Array(required_values));
    if objects
        .iter()
        .all(|object| object.get("additionalProperties") == Some(&Value::Bool(false)))
    {
        result.insert("additionalProperties".to_string(), Value::Bool(false));
    }
    Option::Some(result)
}

fn plain_json(value: &Value) -> Option<Value> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Option::Some(value.clone()),
        Value::Array(items) => Option::Some(Value::Array(
            items.iter().filter_map(plain_json).collect(),
        )),
        Value::Object(record) => {
            let mut result = Map::new();
            for (key, item) in record {
                if let Some(copied) = plain_json(item) {
                    result.insert(key.clone(), copied);
                }
            }
            Option::Some(Value::Object(result))
        }
    }
}

fn compact_map(map: &Value) -> Option<Value> {
    let Value::Object(record) = map else { return compact(map) };
    let mut result = Map::new();
    for (name, value) in record {
        if let Some(compacted) = compact(value) {
            result.insert(name.clone(), compacted);
        }
    }
    Option::Some(Value::Object(result))
}

fn unique_branches(branches: Vec<Value>) -> Vec<Value> {
    let mut seen: Vec<String> = Vec::new();
    let mut unique: Vec<Value> = Vec::new();
    for branch in branches {
        let text = canonical_text(&branch);
        if seen.contains(&text) {
            continue;
        }
        seen.push(text);
        unique.push(branch);
    }
    unique
}

fn spread(earlier: &Map<String, Value>, later: &Map<String, Value>) -> Map<String, Value> {
    let mut result = Map::new();
    for (key, value) in earlier {
        result.insert(key.clone(), value.clone());
    }
    for (key, value) in later {
        result.insert(key.clone(), value.clone());
    }
    result
}

fn compact(schema: &Value) -> Option<Value> {
    match schema {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => return Option::Some(schema.clone()),
        Value::Array(items) => {
            return Option::Some(Value::Array(items.iter().filter_map(compact).collect()));
        }
        Value::Object(_) => {}
    }
    let Value::Object(record) = schema else { return None };
    let mut result = Map::new();
    for (key, value) in record {
        if key == "$schema" || VALIDATION_KEYS.contains(&key.as_str()) {
            continue;
        }
        let compacted = if VALUE_KEYS.contains(&key.as_str()) {
            plain_json(value)
        } else if SCHEMA_MAPS.contains(&key.as_str()) {
            compact_map(value)
        } else {
            compact(value)
        };
        if let Some(compacted) = compacted {
            result.insert(key.clone(), compacted);
        }
    }
    if let Some(Value::Array(any_of)) = result.get("anyOf").cloned() {
        let flattened: Vec<Value> = any_of
            .iter()
            .flat_map(|branch| {
                if is_bare_any_of(branch) {
                    match branch {
                        Value::Object(record) => match record.get("anyOf") {
                            Some(Value::Array(items)) => items.clone(),
                            _ => vec![branch.clone()],
                        },
                        _ => vec![branch.clone()],
                    }
                } else {
                    vec![branch.clone()]
                }
            })
            .collect();
        let unique = unique_branches(flattened);
        let only_object = match unique.first() {
            Some(Value::Object(record)) => Option::Some(record.clone()),
            _ => None,
        };
        if unique.len() == 1
            && let Some(only) = only_object
        {
            let mut rest = result.clone();
            rest.shift_remove("anyOf");
            result = spread(&only, &rest);
        } else {
            result.insert("anyOf".to_string(), Value::Array(unique));
        }
    }
    for union in ["oneOf", "anyOf"] {
        let Some(Value::Array(branches)) = result.get(union).cloned() else { continue };
        if let Option::Some(merged) = merge_tagged_objects(&branches)
            && unit_length(&Value::Object(merged.clone())) < unit_length(&Value::Array(branches))
        {
            let mut rest = result.clone();
            rest.shift_remove(union);
            result = spread(&merged, &rest);
        }
        break;
    }
    Option::Some(Value::Object(result))
}

fn advertised_compact(request: &Value) -> Result<Value, String> {
    let schema = request.get("schema").ok_or_else(invalid)?;
    compact(schema).ok_or_else(invalid)
}

fn adv_plain_json(value: &Value) -> Option<Value> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Some(value.clone()),
        Value::Array(items) => {
            let mut out: Vec<Value> = Vec::new();
            for item in items {
                if let Some(converted) = adv_plain_json(item) {
                    out.push(converted);
                }
            }
            Some(Value::Array(out))
        }
        Value::Object(record) => {
            if record.len() == 1 && record.get("__openbotUndefined") == Some(&Value::Bool(true)) {
                return None;
            }
            let mut out = Map::new();
            for (key, entry) in record.iter() {
                if let Some(converted) = adv_plain_json(entry) {
                    out.insert(key.clone(), converted);
                }
            }
            Some(Value::Object(out))
        }
    }
}

fn adv_op_plain_json(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let converted = record.get("value").and_then(adv_plain_json);
    let text = match converted {
        Some(value) => value.to_string(),
        None => "undefined".to_string(),
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn adv_op_compact_map(request: &Value) -> Result<Value, String> {
    let entries = request.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Map::new();
    for entry in &entries {
        let Some(record) = entry.as_object() else {
            continue;
        };
        if record.get("has") != Some(&Value::Bool(true)) {
            continue;
        }
        let name = record.get("name").and_then(Value::as_str).unwrap_or("");
        out.insert(name.to_string(), record.get("value").cloned().unwrap_or(Value::Null));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn adv_op_unique_branches(request: &Value) -> Result<Value, String> {
    let branches = request.get("branches").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for branch in &branches {
        let text = branch.to_string();
        if !seen.contains(&text) {
            seen.push(text);
            out.push(branch.clone());
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "compactMap" => adv_op_compact_map(&request),
        "uniqueBranches" => adv_op_unique_branches(&request),
        "plainJson" => adv_op_plain_json(&request),
        "advertisedCompact" => advertised_compact(&request),
        "mergeTagged" => {
            let branches = request.get("branches").and_then(Value::as_array).cloned().unwrap_or_default();
            let rendered = match merge_tagged_objects(&branches) {
                Some(merged) => Value::Object(merged).to_string(),
                None => "null".to_string(),
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered));
            Ok(Value::Object(out))
        }
        "compactSchema" => {
            let schema = request.get("schema").cloned().unwrap_or(Value::Null);
            let rendered = match compact(&schema) {
                Some(value) => value.to_string(),
                None => String::new(),
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_advertised_schema_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_advertised_schema_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
