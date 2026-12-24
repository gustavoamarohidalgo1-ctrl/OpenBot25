use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn truncate(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn file_owners(request: &Value) -> Result<Value, String> {
    let limit_value = match request.get("titleLimit") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if limit_value.fract() != 0.0 || limit_value < 0.0 {
        return Err(invalid());
    }
    let limit = limit_value as usize;
    let outputs = match request.get("outputs") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let workflows = match request.get("workflows") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let folders = match request.get("folders") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let placement = match request.get("placement") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };

    let mut folder_names: HashMap<String, String> = HashMap::new();
    for folder in &folders {
        let id = string_field(folder, "id")?;
        let name = string_field(folder, "name")?;
        folder_names.insert(id, truncate(&name, limit));
    }

    let mut workflow_names: HashMap<String, (String, Option<(String, String)>)> = HashMap::new();
    for workflow in &workflows {
        let id = string_field(workflow, "id")?;
        let title = string_field(workflow, "title")?;
        let folder_id = placement
            .get(&id)
            .map(|value| match value {
                Value::String(text) => Ok(text.clone()),
                _ => Err(invalid()),
            })
            .transpose()?
            .unwrap_or_default();
        let folder = folder_names
            .get(folder_id.as_str())
            .map(|name| (folder_id.clone(), name.clone()));
        workflow_names.insert(id.clone(), (truncate(&title, limit), folder));
    }

    let mut seen: Vec<String> = Vec::new();
    let mut owners: Vec<Value> = Vec::new();
    for output in &outputs {
        let attachment_id = string_field(output, "attachmentId")?;
        let workflow_id = string_field(output, "workflowId")?;
        let ended_at = nullable_string_field(output, "endedAt")?;
        if seen.contains(&attachment_id) {
            continue;
        }
        let Some((name, folder)) = workflow_names.get(&workflow_id) else {
            continue;
        };
        seen.push(attachment_id.clone());
        let mut workflow_value = Map::new();
        workflow_value.insert("id".to_string(), Value::String(workflow_id.clone()));
        workflow_value.insert("name".to_string(), Value::String(name.clone()));
        workflow_value.insert(
            "folder".to_string(),
            match folder {
                Some((folder_id, folder_name)) => {
                    let mut folder_value = Map::new();
                    folder_value.insert("id".to_string(), Value::String(folder_id.clone()));
                    folder_value.insert("name".to_string(), Value::String(folder_name.clone()));
                    Value::Object(folder_value)
                }
                None => Value::Null,
            },
        );
        let mut owner = Map::new();
        owner.insert("attachmentId".to_string(), Value::String(attachment_id));
        owner.insert("workflow".to_string(), Value::Object(workflow_value));
        owner.insert(
            "createdAt".to_string(),
            ended_at.map(Value::String).unwrap_or(Value::Null),
        );
        owners.push(Value::Object(owner));
    }

    let mut result = Map::new();
    result.insert("owners".to_string(), Value::Array(owners));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "fileOwners" => file_owners(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_file_owners_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_file_owners_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
