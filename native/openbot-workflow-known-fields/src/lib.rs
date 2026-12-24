use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn known_field_error(input: &Map<String, Value>) -> Result<Value, String> {
    let op = input.get("op").and_then(Value::as_i64).ok_or_else(invalid)?;
    let names = input
        .get("names")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let name_set: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
    let fields = input.get("fields").cloned().unwrap_or(Value::Null);
    let known_fields = input
        .get("knownFields")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    for field in known_fields {
        let Some(record) = field.as_object() else {
            continue;
        };
        let Some(field_name) = record.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !name_set.contains(&field_name) {
            continue;
        }
        let values: Vec<String> = record
            .get("values")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let shown = match &fields {
            Value::Object(record) => match record.get(field_name) {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Number(number)) => number.to_string(),
                Some(Value::Bool(flag)) => flag.to_string(),
                Some(Value::Null) | None => "undefined".to_string(),
                Some(other) => serde_json::to_string(other).unwrap_or_default(),
            },
            _ => "undefined".to_string(),
        };
        return Ok(Value::String(format!(
            "Op {op}: {field_name} \"{shown}\" is unknown. Set {field_name} to one of: {}.",
            values.join(", ")
        )));
    }
    Ok(Value::Null)
}

fn note_values(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "patchPresent") {
        return Ok(Value::Null);
    }
    let before = input
        .get("beforeNames")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let keys = input
        .get("patchKeys")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for value in before.iter().chain(keys.iter()) {
        if let Some(text) = value.as_str()
            && !names.iter().any(|seen| seen == text) {
                names.push(text.to_string());
            }
    }
    Ok(Value::Array(names.into_iter().map(Value::String).collect()))
}

fn check_agent_sim(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_of(input, "agentId");
    let known: Vec<String> = input
        .get("agentIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let op = input.get("op").and_then(Value::as_i64).unwrap_or(0);
    match agent_id {
        Some(id) if !id.is_empty() && !known.iter().any(|seen| seen == id) => {
            Ok(Value::String(format!("Op {op}: unknown agent {id}.")))
        }
        _ => Ok(Value::Null),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
"workflowCheckAgentSimAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(check_agent_sim(input)?)
        }
        "workflowNoteValuesAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(note_values(input)?)
        }
        "workflowKnownFieldAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(known_field_error(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_known_fields_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_known_fields_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
