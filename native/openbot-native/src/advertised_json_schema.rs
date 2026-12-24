use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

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

fn is_bare_any_of(value: &Value) -> bool {
    matches!(value, Value::Object(record) if record.len() == 1 && matches!(record.get("anyOf"), Some(Value::Array(_))))
}

fn is_object_branch(value: &Value) -> bool {
    let Value::Object(record) = value else {
        return false;
    };
    record.get("type") == Some(&Value::String("object".to_string()))
        && matches!(record.get("properties"), Some(Value::Object(_)))
        && record
            .keys()
            .all(|key| MERGEABLE_KEYS.contains(&key.as_str()))
}

fn canonical_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => {
            if *flag {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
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
                .map(|(key, item)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_text(item)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

fn unit_length(value: &Value) -> usize {
    canonical_text(value).encode_utf16().count()
}

fn tag_value(property: Option<&Value>) -> Option<String> {
    let record = property.and_then(Value::as_object)?;
    if let Some(Value::String(text)) = record.get("const") {
        return Some(text.clone());
    }
    match record.get("enum") {
        Some(Value::Array(items)) if items.len() == 1 => items[0].as_str().map(str::to_string),
        _ => None,
    }
}

fn required_of(object: &Map<String, Value>) -> Vec<String> {
    match object.get("required") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn merge_tagged_objects(branches: &[Value]) -> Option<Map<String, Value>> {
    let objects: Vec<&Map<String, Value>> = branches
        .iter()
        .filter(|branch| is_object_branch(branch))
        .filter_map(Value::as_object)
        .collect();
    let first = objects.first()?;
    if objects.len() < 2 || objects.len() != branches.len() {
        return None;
    }
    let first_properties = first.get("properties")?.as_object()?;
    let mut tag: Option<String> = None;
    for key in first_properties.keys() {
        let values: Vec<Option<String>> = objects
            .iter()
            .map(|object| {
                let properties = object.get("properties")?.as_object()?;
                tag_value(properties.get(key))
            })
            .collect();
        if values.iter().all(Option::is_some) {
            let texts: Vec<&String> = values.iter().filter_map(Option::as_ref).collect();
            let mut distinct = texts.clone();
            distinct.sort();
            distinct.dedup();
            if distinct.len() == texts.len() {
                tag = Some(key.clone());
                break;
            }
        }
    }
    let tag = tag?;
    let mut properties = Map::new();
    let tag_values: Vec<Value> = objects
        .iter()
        .map(|object| {
            let Some(object_properties) = object.get("properties").and_then(Value::as_object) else {
                return Value::String(String::new());
            };
            Value::String(tag_value(object_properties.get(&tag)).unwrap_or_default())
        })
        .collect();
    properties.insert(
        tag.clone(),
        json!({ "type": "string", "enum": tag_values }),
    );
    for object in &objects {
        let Some(object_properties) = object.get("properties").and_then(Value::as_object) else {
            continue;
        };
        for (name, property) in object_properties {
            if name == &tag {
                continue;
            }
            let Some(seen) = properties.get(name).cloned() else {
                properties.insert(name.clone(), property.clone());
                continue;
            };
            let options: Vec<Value> = if is_bare_any_of(&seen) {
                seen.as_object()
                    .and_then(|record| record.get("anyOf"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| vec![seen.clone()])
            } else {
                vec![seen.clone()]
            };
            let text = canonical_text(property);
            if !options.iter().any(|option| canonical_text(option) == text) {
                let mut merged_options = options;
                merged_options.push(property.clone());
                properties.insert(name.clone(), json!({ "anyOf": merged_options }));
            }
        }
    }
    let first_required = required_of(first);
    let required: Vec<Value> = first_required
        .iter()
        .filter(|name| {
            **name != tag
                && objects
                    .iter()
                    .all(|object| required_of(object).contains(name))
        })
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
    Some(result)
}

fn plain_json(value: &Value) -> Option<Value> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Some(value.clone()),
        Value::Array(items) => Some(Value::Array(items.iter().filter_map(plain_json).collect())),
        Value::Object(record) => {
            let mut result = Map::new();
            for (key, item) in record {
                if let Some(copied) = plain_json(item) {
                    result.insert(key.clone(), copied);
                }
            }
            Some(Value::Object(result))
        }
    }
}

fn compact_map(map: &Value) -> Option<Value> {
    let Value::Object(record) = map else {
        return compact(map);
    };
    let mut result = Map::new();
    for (name, value) in record {
        if let Some(compacted) = compact(value) {
            result.insert(name.clone(), compacted);
        }
    }
    Some(Value::Object(result))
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
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            return Some(schema.clone());
        }
        Value::Array(items) => {
            return Some(Value::Array(items.iter().filter_map(compact).collect()));
        }
        Value::Object(_) => {}
    }
    let Value::Object(record) = schema else {
        return None;
    };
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
                    branch
                        .as_object()
                        .and_then(|obj| obj.get("anyOf"))
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_else(|| vec![branch.clone()])
                } else {
                    vec![branch.clone()]
                }
            })
            .collect();
        let unique = unique_branches(flattened);
        if unique.len() == 1
            && let Some(Value::Object(only)) = unique.first()
        {
            let mut rest = result.clone();
            rest.shift_remove("anyOf");
            result = spread(only, &rest);
        } else {
            result.insert("anyOf".to_string(), Value::Array(unique));
        }
    }
    for union in ["oneOf", "anyOf"] {
        let Some(Value::Array(branches)) = result.get(union).cloned() else {
            continue;
        };
        if let Some(merged) = merge_tagged_objects(&branches)
            && unit_length(&Value::Object(merged.clone())) < unit_length(&Value::Array(branches))
        {
            let mut rest = result.clone();
            rest.shift_remove(union);
            result = spread(&merged, &rest);
        }
        break;
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_advertised_json_schema_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let schema: Value = serde_json::from_slice(raw).ok()?;
        let compacted = compact(&schema)?;
        if !compacted.is_object() {
            return None;
        }
        CString::new(serde_json::to_vec(&compacted).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_schema_and_validation_keys_and_preserves_utf8() {
        let input = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": {
                "note": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": 200,
                    "description": "Use — dash and café"
                }
            },
            "required": ["note"]
        });
        let out = compact(&input).expect("compacted");
        assert!(out.get("$schema").is_none());
        assert!(out["properties"]["note"].get("minLength").is_none());
        assert_eq!(out["properties"]["note"]["description"], "Use — dash and café");
    }

    #[test]
    fn merges_tagged_object_union() {
        let input = json!({
            "anyOf": [
                {
                    "type": "object",
                    "properties": {
                        "kind": { "const": "a" },
                        "shared": { "type": "string" },
                        "onlyA": { "type": "number" }
                    },
                    "required": ["kind", "shared"],
                    "additionalProperties": false
                },
                {
                    "type": "object",
                    "properties": {
                        "kind": { "const": "b" },
                        "shared": { "type": "string" },
                        "onlyB": { "type": "boolean" }
                    },
                    "required": ["kind", "shared"],
                    "additionalProperties": false
                }
            ]
        });
        let out = compact(&input).expect("merged");
        assert_eq!(out["type"], "object");
        assert_eq!(out["properties"]["kind"]["enum"], json!(["a", "b"]));
        assert_eq!(out["required"], json!(["kind", "shared"]));
        assert_eq!(out["additionalProperties"], json!(false));
    }
}
