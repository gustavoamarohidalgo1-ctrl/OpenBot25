use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_str_array(value: &Value, key: &str) -> Option<Vec<String>> {
    let items = value.get(key)?.as_array()?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        result.push(item.as_str()?.to_string());
    }
    Some(result)
}


fn pairs_json(pairs: &[(String, String)]) -> String {
    let values: Vec<Value> = pairs
        .iter()
        .map(|(id, value)| Value::Array(vec![Value::String(id.clone()), Value::String(value.clone())]))
        .collect();
    Value::Array(values).to_string()
}

fn place_outputs(nodes: &[Value]) -> Vec<(String, String)> {
    let mut places = Vec::new();
    for node in nodes {
        if node.get("kind").and_then(Value::as_str) != Some("output") {
            continue;
        }
        let fields = match node.get("fields") {
            Some(value) => value,
            None => continue,
        };
        if fields.get("target").and_then(Value::as_str) != Some("channel") {
            continue;
        }
        let id = match node.get("id").and_then(Value::as_str) {
            Some(value) => value.to_string(),
            None => continue,
        };
        let pair = vec![
            fields.get("connectionId").cloned().unwrap_or(Value::Null),
            fields.get("placeId").cloned().unwrap_or(Value::Null),
        ];
        places.push((id, Value::Array(pair).to_string()));
    }
    places
}

fn admin_nodes(entries: &[Value], display_keys: &[String]) -> Vec<(String, String)> {
    let mut nodes = Vec::new();
    for entry in entries {
        if entry.get("needsAdmin").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let id = match entry.get("id").and_then(Value::as_str) {
            Some(value) => value.to_string(),
            None => continue,
        };
        let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
        let mut fields: Vec<(String, Value)> = Vec::new();
        if let Some(object) = entry.get("fields").and_then(Value::as_object) {
            for (key, value) in object {
                if display_keys.iter().any(|display| display == key) {
                    continue;
                }
                fields.push((key.clone(), value.clone()));
            }
        }
        fields.sort_by(|left, right| left.0.cmp(&right.0));
        let field_values: Vec<Value> = fields
            .into_iter()
            .map(|(key, value)| Value::Array(vec![Value::String(key), value]))
            .collect();
        let encoded = Value::Array(vec![Value::String(kind.to_string()), Value::Array(field_values)]).to_string();
        nodes.push((id, encoded));
    }
    nodes
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "placeOutputs" => {
            let nodes = request.get("nodes").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            string_result(pairs_json(&place_outputs(nodes)))
        }
        "adminNodes" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let display_keys = field_str_array(&request, "displayKeys").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(pairs_json(&admin_nodes(entries, &display_keys)))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_access_builders_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_access_builders_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
