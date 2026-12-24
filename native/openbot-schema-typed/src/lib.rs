use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn union_of(schema: &Map<String, Value>) -> Vec<&Value> {
    let mut values = Vec::new();
    for field in ["anyOf", "oneOf"] {
        if let Some(Value::Array(items)) = schema.get(field) {
            values.extend(items.iter());
        }
    }
    values
}

fn branches(schema: &Map<String, Value>) -> Vec<&Map<String, Value>> {
    let mut found = vec![schema];
    for branch in union_of(schema) {
        if let Value::Object(record) = branch {
            found.extend(branches(record));
        }
    }
    found
}

fn subschema(schema: &Map<String, Value>, part: &dyn Fn(&Map<String, Value>) -> Vec<Value>) -> Option<Value> {
    let mut found: Vec<Value> = Vec::new();
    for branch in branches(schema) {
        found.extend(part(branch));
    }
    if found.is_empty() {
        return None;
    }
    if found.len() == 1 {
        let only = found.into_iter().next()?;
        if only.is_object() {
            return Some(only);
        }
        let mut synthetic = Map::new();
        synthetic.insert("anyOf".to_string(), Value::Array(vec![only]));
        return Some(Value::Object(synthetic));
    }
    let mut synthetic = Map::new();
    synthetic.insert("anyOf".to_string(), Value::Array(found));
    Some(Value::Object(synthetic))
}

fn items_schema(schema: &Map<String, Value>) -> Option<Value> {
    subschema(schema, &|branch| match branch.get("items") {
        Some(value @ Value::Object(_)) => vec![value.clone()],
        _ => Vec::new(),
    })
}

fn property_schema(schema: &Map<String, Value>, key: &str) -> Option<Value> {
    subschema(schema, &|branch| {
        if let Some(Value::Object(properties)) = branch.get("properties")
            && let Some(value) = properties.get(key)
        {
            return vec![value.clone()];
        }
        if let Some(value @ Value::Object(_)) = branch.get("additionalProperties") {
            return vec![value.clone()];
        }
        if matches!(branch.get("properties"), Some(Value::Object(_)))
            && branch.get("additionalProperties") != Some(&Value::Bool(false))
        {
            return vec![Value::Object(Map::new())];
        }
        Vec::new()
    })
}

fn accepted_types(schema: &Map<String, Value>) -> Option<BTreeSet<String>> {
    let union = union_of(schema);
    if !schema.contains_key("type") && union.is_empty() {
        return None;
    }
    let mut types: BTreeSet<String> = BTreeSet::new();
    match schema.get("type") {
        Some(Value::String(text)) => {
            types.insert(text.clone());
        }
        Some(Value::Array(items)) => {
            for item in items {
                if let Value::String(text) = item {
                    types.insert(text.clone());
                }
            }
        }
        _ => {}
    }
    for branch in union {
        let Value::Object(record) = branch else { return None };
        let branch_types = accepted_types(record)?;
        types.extend(branch_types);
    }
    Option::Some(types)
}

fn is_number_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    if index < bytes.len() && bytes[index] == b'-' {
        index += 1;
    }
    if index >= bytes.len() {
        return false;
    }
    if bytes[index] == b'0' {
        index += 1;
    } else if bytes[index].is_ascii_digit() {
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    } else {
        return false;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        if index >= bytes.len() || !bytes[index].is_ascii_digit() {
            return false;
        }
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
        index += 1;
        if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
            index += 1;
        }
        if index >= bytes.len() || !bytes[index].is_ascii_digit() {
            return false;
        }
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    index == bytes.len()
}

fn typed_text(text: &str, types: Option<&BTreeSet<String>>) -> Value {
    let Some(types) = types else {
        return Value::String(text.to_string());
    };
    if types.contains("string") {
        return Value::String(text.to_string());
    }
    let trimmed = js_trim(text);
    if (types.contains("number") || types.contains("integer"))
        && is_number_text(trimmed)
        && let Ok(number) = trimmed.parse::<f64>()
        && let Some(json_number) = serde_json::Number::from_f64(number)
    {
        let accepted = if number.fract() == 0.0 {
            number.abs() <= 9_007_199_254_740_991.0
        } else {
            number.is_finite() && types.contains("number")
        };
        if accepted {
            return Value::Number(json_number);
        }
    }
    if types.contains("boolean") && (trimmed == "true" || trimmed == "false") {
        return Value::Bool(trimmed == "true");
    }
    if types.contains("null") && trimmed == "null" {
        return Value::Null;
    }
    if ((types.contains("array") && trimmed.starts_with('[')) || (types.contains("object") && trimmed.starts_with('{')))
        && let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
    {
        if parsed.is_array() && types.contains("array") {
            return parsed;
        }
        if parsed.is_object() && types.contains("object") {
            return parsed;
        }
    }
    Value::String(text.to_string())
}

fn as_record(value: &Value) -> Option<&Map<String, Value>> {
    match value {
        Value::Object(record) => Option::Some(record),
        _ => None,
    }
}

fn typed_value(value: &Value, schema: &Map<String, Value>) -> Value {
    let typed = match value {
        Value::String(text) => typed_text(text, accepted_types(schema).as_ref()),
        _ => value.clone(),
    };
    if let Value::Array(items) = &typed {
        let Some(items_value) = items_schema(schema) else {
            return typed;
        };
        let Some(items_record) = as_record(&items_value) else { return typed };
        return Value::Array(
            items
                .iter()
                .map(|item| typed_value(item, items_record))
                .collect(),
        );
    }
    let Some(record) = as_record(&typed) else { return typed };
    let mut mapped = Map::new();
    for (key, item) in record {
        match property_schema(schema, key).as_ref().and_then(as_record) {
            Some(property) => {
                mapped.insert(key.clone(), typed_value(item, property));
            }
            None => {
                mapped.insert(key.clone(), item.clone());
            }
        }
    }
    Value::Object(mapped)
}

fn needs_structure(schema: &Map<String, Value>) -> bool {
    match accepted_types(schema) {
        Some(types) => !types.contains("null") && (types.contains("object") || types.contains("array")),
        None => false,
    }
}

fn null_paths(value: &Value, schema: &Map<String, Value>, path: &mut [String], found: &mut Vec<String>) {
    if let Value::Array(items) = value {
        let Some(items_value) = items_schema(schema) else { return };
        let Some(items_record) = as_record(&items_value) else { return };
        for (index, item) in items.iter().enumerate() {
            let mut item_path = path.to_owned();
            item_path.push(index.to_string());
            if item.is_null() {
                if needs_structure(items_record) {
                    found.push(item_path.join("."));
                }
            } else {
                null_paths(item, items_record, &mut item_path, found);
            }
        }
        return;
    }
    let Some(record) = as_record(value) else { return };
    for (key, item) in record {
        let Some(property_value) = property_schema(schema, key) else { continue };
        let Some(property) = as_record(&property_value) else { continue };
        let mut item_path = path.to_owned();
        item_path.push(key.clone());
        null_paths(item, property, &mut item_path, found);
    }
}

fn record_field<'a>(request: &'a Value, field: &str) -> Result<&'a Map<String, Value>, String> {
    match request.get(field) {
        Some(Value::Object(record)) => Ok(record),
        _ => Err(invalid()),
    }
}

fn with_schema_types(request: &Value) -> Result<Value, String> {
    let args = record_field(request, "args")?;
    let schema = record_field(request, "schema")?;
    Ok(typed_value(&Value::Object(args.clone()), schema))
}

fn null_structured_item_paths(request: &Value) -> Result<Value, String> {
    let args = record_field(request, "args")?;
    let schema = record_field(request, "schema")?;
    let mut found: Vec<String> = Vec::new();
    null_paths(&Value::Object(args.clone()), schema, &mut Vec::new(), &mut found);
    let mut result = Map::new();
    result.insert(
        "paths".to_string(),
        Value::Array(found.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn st_accepted(schema: &Value) -> Option<Vec<String>> {
    let record = schema.as_object()?;
    let mut union: Vec<Value> = Vec::new();
    for key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(items)) = record.get(key) {
            union.extend(items.iter().cloned());
        }
    }
    let type_value = record.get("type");
    if type_value.is_none() && union.is_empty() {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    let mut push_name = |name: &str, out: &mut Vec<String>| {
        if !out.iter().any(|known| known == name) {
            out.push(name.to_string());
        }
    };
    match type_value {
        Some(Value::String(text)) => push_name(text, &mut out),
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    push_name(text, &mut out);
                }
            }
        }
        _ => {}
    }
    for branch in &union {
        if !branch.is_object() {
            return None;
        }
        let branch_types = st_accepted(branch)?;
        for name in &branch_types {
            push_name(name, &mut out);
        }
    }
    Some(out)
}

fn st_op_accepted_types(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let schema = record.get("schema").cloned().unwrap_or(Value::Null);
    let mut result = Map::new();
    match st_accepted(&schema) {
        Some(names) => {
            result.insert(
                "value".to_string(),
                Value::Array(names.into_iter().map(Value::String).collect()),
            );
        }
        None => {
            result.insert("value".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(result))
}

fn st_branches(schema: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = vec![schema.clone()];
    if let Some(record) = schema.as_object() {
        for key in ["anyOf", "oneOf"] {
            if let Some(Value::Array(items)) = record.get(key) {
                for item in items {
                    if item.is_object() {
                        out.extend(st_branches(item));
                    }
                }
            }
        }
    }
    out
}

fn st_subschema(schema: &Value, part: &dyn Fn(&Map<String, Value>) -> Vec<Value>) -> Option<Value> {
    let mut found: Vec<Value> = Vec::new();
    for branch in st_branches(schema) {
        if let Some(record) = branch.as_object() {
            found.extend(part(record));
        }
    }
    if found.is_empty() {
        return None;
    }
    if found.len() == 1 && found[0].is_object() {
        return found.into_iter().next();
    }
    let mut wrapped = Map::new();
    wrapped.insert("anyOf".to_string(), Value::Array(found));
    Some(Value::Object(wrapped))
}

fn st_needs_structure(schema: &Value) -> bool {
    match st_accepted(schema) {
        Some(types) => {
            !types.iter().any(|kind| kind == "null")
                && types.iter().any(|kind| kind == "object" || kind == "array")
        }
        None => false,
    }
}

fn st_null_paths(value: &Value, schema: &Value, path: &mut Vec<String>, out: &mut Vec<String>) {
    if let Value::Array(items) = value {
        let items_schema = st_subschema(schema, &|branch: &Map<String, Value>| match branch.get("items") {
            Some(entry) if entry.is_object() => vec![entry.clone()],
            _ => Vec::new(),
        });
        let Some(items_schema) = items_schema else {
            return;
        };
        for (index, item) in items.iter().enumerate() {
            let mut item_path = path.clone();
            item_path.push(index.to_string());
            if item.is_null() {
                if st_needs_structure(&items_schema) {
                    out.push(item_path.join("."));
                }
            } else {
                st_null_paths(item, &items_schema, &mut item_path, out);
            }
        }
        return;
    }
    if let Value::Object(record) = value {
        for (key, item) in record.iter() {
            let property = st_subschema(schema, &|branch: &Map<String, Value>| {
                if let Some(properties) = branch.get("properties").and_then(Value::as_object) {
                    if let Some(found) = properties.get(key) {
                        return vec![found.clone()];
                    }
                }
                if let Some(additional) = branch.get("additionalProperties") {
                    if additional.is_object() {
                        return vec![additional.clone()];
                    }
                }
                if branch.get("properties").map_or(false, Value::is_object)
                    && branch.get("additionalProperties") != Some(&Value::Bool(false))
                {
                    return vec![Value::Object(Map::new())];
                }
                Vec::new()
            });
            if let Some(property_schema) = property {
                let mut item_path = path.clone();
                item_path.push(key.clone());
                st_null_paths(item, &property_schema, &mut item_path, out);
            }
        }
    }
}

fn st_op_null_paths(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let value = record.get("value").cloned().unwrap_or(Value::Null);
    let schema = record.get("schema").cloned().unwrap_or(Value::Null);
    let mut path: Vec<String> = record
        .get("path")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    st_null_paths(&value, &schema, &mut path, &mut out);
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(out.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "nullPaths" => st_op_null_paths(&request),
        "acceptedTypes" => st_op_accepted_types(&request),
        "withSchemaTypes" => with_schema_types(&request),
        "nullStructuredItemPaths" => null_structured_item_paths(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_schema_typed_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_schema_typed_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
