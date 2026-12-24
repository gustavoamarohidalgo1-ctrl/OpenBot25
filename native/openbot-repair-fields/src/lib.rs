use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn repaired_lookup(map: &Map<String, Value>, value: &Value) -> Value {
    let key = serde_json::to_string(value).unwrap_or_default();
    map.get(&key).cloned().unwrap_or_else(|| value.clone())
}

fn ref_revision(value: &str) -> Option<i64> {
    let mut parts = value.split(':');
    let first = parts.next()?;
    let middle = parts.next()?;
    let last = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if first.is_empty() || !first.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    if middle.is_empty() || middle.chars().any(|character| character.is_whitespace()) {
        return None;
    }
    if last.is_empty() || !last.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    first.parse::<i64>().ok()
}

fn repair_fields_all(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = input.get("tool").and_then(Value::as_str).unwrap_or("");
    let empty = Map::new();
    let fields = input.get("fields").and_then(Value::as_object).unwrap_or(&empty);
    let repaired_map = input
        .get("repairedMap")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let target_tools = input
        .get("targetTools")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let is_target_tool = target_tools.iter().any(|entry| entry.as_str() == Some(tool));
    let wait_states = input
        .get("waitStates")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let target_wait_states = input
        .get("targetWaitStates")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut args = fields.clone();
    if is_target_tool
        && !args.contains_key("target")
        && let Some(reference) = args.get("ref").and_then(Value::as_str).map(|text| text.to_string())
    {
        args.remove("ref");
        let repaired = repaired_lookup(repaired_map, &Value::String(reference));
        args.insert("target".to_string(), repaired);
    }
    for key in ["target", "source", "submitTarget"] {
        if let Some(value) = args.get(key).cloned() {
            let repaired = repaired_lookup(repaired_map, &value);
            args.insert(key.to_string(), repaired);
        }
    }
    match args.get("targets").cloned() {
        Some(Value::Array(items)) => {
            let repaired_items = items
                .iter()
                .map(|item| repaired_lookup(repaired_map, item))
                .collect::<Vec<Value>>();
            args.insert("targets".to_string(), Value::Array(repaired_items));
        }
        Some(Value::Object(records)) => {
            let mut mapped = Map::new();
            for (key, value) in &records {
                mapped.insert(key.clone(), repaired_lookup(repaired_map, value));
            }
            args.insert("targets".to_string(), Value::Object(mapped));
        }
        _ => {}
    }
    if tool == "type" && !args.contains_key("mode") {
        let replace = args.get("replace").and_then(Value::as_bool);
        let clear = args.get("clear").and_then(Value::as_bool);
        args.remove("replace");
        args.remove("clear");
        let flag = replace.or(clear);
        if let Some(value) = flag {
            args.insert(
                "mode".to_string(),
                Value::String(if value { "replace" } else { "append" }.to_string()),
            );
        }
    }
    if tool == "wait_for" {
        args.remove("snapshot");
        let state_value = args.remove("state");
        let condition = args.remove("condition");
        let condition_text = condition.as_ref().and_then(Value::as_str).map(|text| text.to_string());
        let redundant = matches!(
            (&condition_text, args.get(condition_text.as_deref().unwrap_or(""))),
            (Some(_), Some(_))
        );
        if !redundant
            && let Some(value) = condition
        {
            args.insert("condition".to_string(), value);
        }
        let mapped = match &state_value {
            Some(Value::String(text)) => wait_states
                .get(text)
                .and_then(Value::as_str)
                .map(|mapped_text| Value::String(mapped_text.to_string()))
                .unwrap_or_else(|| Value::String(text.clone())),
            other => other.clone().unwrap_or(Value::Null),
        };
        let mapped_text = match &mapped {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            _ => String::new(),
        };
        let keep = state_value.is_some()
            && !(args.contains_key("target")
                && target_wait_states
                    .iter()
                    .any(|entry| entry.as_str() == Some(mapped_text.as_str())));
        if keep {
            args.insert("state".to_string(), mapped);
        }
    }
    if tool == "fill_fields"
        && let Some(Value::Array(items)) = args.get("fields").cloned()
    {
        {
            let mut mapped_items: Vec<Value> = Vec::new();
            for item in &items {
                match item.as_object() {
                    Some(record) if !record.contains_key("text") => {
                        match record.get("value").and_then(Value::as_str) {
                            Some(text) => {
                                let mut copy = record.clone();
                                copy.remove("value");
                                copy.insert("text".to_string(), Value::String(text.to_string()));
                                mapped_items.push(Value::Object(copy));
                            }
                            None => mapped_items.push(item.clone()),
                        }
                    }
                    _ => mapped_items.push(item.clone()),
                }
            }
            args.insert("fields".to_string(), Value::Array(mapped_items.clone()));
            if !args.contains_key("revision") {
                let mut revisions: Vec<i64> = Vec::new();
                let mut only: Option<i64> = None;
                for item in &mapped_items {
                    if let Some(record) = item.as_object()
                        && let Some(reference) = record.get("ref").and_then(Value::as_str)
                        && let Some(revision) = ref_revision(reference)
                        && !revisions.contains(&revision)
                    {
                        revisions.push(revision);
                        only = Some(revision);
                    }
                }
                if revisions.len() == 1
                    && let Some(revision) = only
                {
                    args.insert("revision".to_string(), Value::from(revision));
                }
            }
        }
    }
    Ok(Value::Object(args))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "repairFieldsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(repair_fields_all(input)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_repair_fields_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_repair_fields_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
