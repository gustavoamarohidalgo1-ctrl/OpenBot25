use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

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
    let schema = request.get("schema").ok_or_else(invalid)?;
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
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pointerTarget" => sl_op_pointer_target(&request),
        "hasSchemaLoop" => has_schema_loop(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_schema_loops_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_schema_loops_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
