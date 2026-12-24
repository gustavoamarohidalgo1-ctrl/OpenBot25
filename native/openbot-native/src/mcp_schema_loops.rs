use serde::Deserialize;
use serde_json::{Deserializer, Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

const DATA_KEYS: [&str; 4] = ["const", "default", "enum", "examples"];
const SCHEMA_MAPS: [&str; 5] = [
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];
const RECURSIVE_KEYS: [&str; 2] = ["$recursiveRef", "$dynamicRef"];
const MAX_DEPTH: usize = 256;
const DEEPEST_SCHEMA: usize = 512;

fn nesting(text: &str) -> usize {
    let (mut deepest, mut open) = (0usize, 0usize);
    let mut in_text = false;
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => in_text = !in_text,
            b'\\' if in_text => {
                bytes.next();
            }
            b'[' | b'{' if !in_text => {
                open += 1;
                deepest = deepest.max(open);
            }
            b']' | b'}' if !in_text => open = open.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn schema_of(text: &str) -> Value {
    if nesting(text) > DEEPEST_SCHEMA {
        return Value::Null;
    }
    let mut reader = Deserializer::from_str(text);
    reader.disable_recursion_limit();
    Value::deserialize(&mut reader).unwrap_or(Value::Null)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Option::Some(byte - b'0'),
        b'a'..=b'f' => Option::Some(byte - b'a' + 10),
        b'A'..=b'F' => Option::Some(byte - b'A' + 10),
        _ => None,
    }
}

fn safe_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let Some(high) = bytes.get(index + 1).and_then(|byte| hex_value(*byte)) else {
                return text.to_string();
            };
            let Some(low) = bytes.get(index + 2).and_then(|byte| hex_value(*byte)) else {
                return text.to_string();
            };
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| text.to_string())
}

fn pointer_target<'a>(root: &'a Value, reference: &str) -> Option<&'a Map<String, Value>> {
    if reference != "#" && !reference.starts_with("#/") {
        return None;
    }
    let mut node = root;
    if reference != "#" {
        for raw in reference[2..].split('/') {
            let token = safe_decode(raw).replace("~1", "/").replace("~0", "~");
            if let Value::Array(items) = node {
                if token.is_empty()
                    || !token.bytes().all(|byte| byte.is_ascii_digit())
                    || (token.len() > 1 && token.starts_with('0'))
                {
                    return None;
                }
                let position: usize = token.parse().ok()?;
                node = items.get(position)?;
            } else if let Value::Object(record) = node {
                node = record.get(&token)?;
            } else {
                return None;
            }
        }
    }
    match node {
        Value::Object(record) => Option::Some(record),
        _ => None,
    }
}

fn loops(
    root: &Value,
    node: &Value,
    depth: usize,
    open: &mut BTreeSet<String>,
    checked: &mut BTreeSet<String>,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    if let Value::Array(items) = node {
        return items.iter().any(|item| loops(root, item, depth + 1, open, checked));
    }
    let Value::Object(record) = node else { return false };
    if RECURSIVE_KEYS
        .iter()
        .any(|key| matches!(record.get(*key), Some(Value::String(_))))
    {
        return true;
    }
    if let Some(Value::String(reference)) = record.get("$ref")
        && !checked.contains(reference)
    {
        if open.contains(reference) {
            return true;
        }
        if let Some(target) = pointer_target(root, reference) {
            open.insert(reference.clone());
            let found = loops(root, &Value::Object(target.clone()), depth + 1, open, checked);
            open.remove(reference);
            if found {
                return true;
            }
            checked.insert(reference.clone());
        }
    }
    record.iter().any(|(key, value)| {
        if key == "$ref" || DATA_KEYS.contains(&key.as_str()) {
            return false;
        }
        if SCHEMA_MAPS.contains(&key.as_str())
            && let Value::Object(children) = value
        {
            return children
                .values()
                .any(|child| loops(root, child, depth + 1, open, checked));
        }
        loops(root, value, depth + 1, open, checked)
    })
}

fn has_schema_loop(request: &Value) -> Result<Value, String> {
    let given = request.get("schema").ok_or_else(invalid)?;
    let read = given.as_str().map(schema_of);
    let schema = read.as_ref().unwrap_or(given);
    let mut result = Map::new();
    result.insert(
        "hasLoop".to_string(),
        Value::Bool(loops(
            schema,
            schema,
            0,
            &mut BTreeSet::new(),
            &mut BTreeSet::new(),
        )),
    );
    Ok(Value::Object(result))
}

fn sl_op_pointer_target(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reference = record.get("ref").and_then(Value::as_str).unwrap_or("");
    let tokens: Vec<String> = record
        .get("tokens")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let undefined_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String("undefined".to_string()));
        Ok(Value::Object(result))
    };
    if reference != "#" && !reference.starts_with("#/") {
        return undefined_result();
    }
    let mut node = record.get("root").cloned().unwrap_or(Value::Null);
    for token in &tokens {
        let decoded = token.replace("~1", "/").replace("~0", "~");
        let next = match &node {
            Value::Array(items) => {
                let valid_index = !decoded.is_empty()
                    && decoded.bytes().all(|byte| byte.is_ascii_digit())
                    && !(decoded.len() > 1 && decoded.starts_with('0'));
                if !valid_index {
                    None
                } else {
                    decoded.parse::<usize>().ok().and_then(|index| items.get(index).cloned())
                }
            }
            Value::Object(entries) => entries.get(&decoded).cloned(),
            _ => None,
        };
        match next {
            Some(value) => node = value,
            None => return undefined_result(),
        }
    }
    let rendered = if node.is_object() {
        node.to_string()
    } else {
        "undefined".to_string()
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(rendered));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pointerTarget" => sl_op_pointer_target(&request),
        "hasSchemaLoop" => has_schema_loop(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_schema_loops_v1(request: *const c_char) -> *mut c_char {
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
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
