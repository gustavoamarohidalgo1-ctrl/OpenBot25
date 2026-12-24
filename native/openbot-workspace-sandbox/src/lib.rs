use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn strings_result(values: Vec<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(values.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn enforced(request: &Value) -> bool {
    field_str(request, "access") == Some("workspace")
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        if !out.iter().any(|existing| existing == &value) {
            out.push(value);
        }
    }
    out
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "sandboxMode" => string_result(
            if enforced(&request) {
                "workspace-write".to_string()
            } else {
                "danger-full-access".to_string()
            },
        ),
        "approvalPolicy" => {
            let asks_first = field_bool(&request, "asksFirst").unwrap_or(false);
            string_result(
                if asks_first && !enforced(&request) {
                    "untrusted".to_string()
                } else {
                    "on-request".to_string()
                },
            )
        }
        "effectiveFolders" => {
            let own = string_array(&request, "own")?;
            let channel = string_array(&request, "channel")?;
            let mut out = own.clone();
            for folder in channel {
                if !own.iter().any(|existing| existing == &folder) {
                    out.push(folder);
                }
            }
            strings_result(out)
        }
        "existingFolders" => {
            let effective = string_array(&request, "effective")?;
            let found = match request.get("found") {
                Some(Value::Array(items)) => items,
                _ => return Err(invalid()),
            };
            if found.len() != effective.len() {
                return Err(invalid());
            }
            let mut out = Vec::new();
            for (index, folder) in effective.into_iter().enumerate() {
                if found[index] == Value::Bool(true) {
                    out.push(folder);
                }
            }
            strings_result(out)
        }
        "unwritableFolders" => {
            let existing = string_array(&request, "existing")?;
            let unwritable = string_array(&request, "unwritable")?;
            strings_result(
                existing
                    .into_iter()
                    .filter(|folder| unwritable.iter().any(|candidate| candidate == folder))
                    .collect(),
            )
        }
        "writableRoots" => {
            let workspace_path = field_str(&request, "workspacePath").ok_or_else(invalid)?;
            let shared_root = field_str(&request, "sharedRoot").ok_or_else(invalid)?;
            let mut out = vec![workspace_path.to_string(), shared_root.to_string()];
            out.extend(string_array(&request, "existing")?);
            strings_result(out)
        }
        "excludedFolders" => {
            if !enforced(&request) {
                return strings_result(Vec::new());
            }
            match request.get("excluded") {
                Some(Value::Array(items)) => {
                    let mut out = Vec::new();
                    for item in items {
                        match item {
                            Value::String(text) => out.push(text.clone()),
                            _ => return Err(invalid()),
                        }
                    }
                    strings_result(out)
                }
                _ => strings_result(Vec::new()),
            }
        }
        "confinedWrites" => {
            let path_prep = match request.get("paths") {
                Some(Value::Array(items)) => items,
                _ => return Err(invalid()),
            };
            let result = enforced(&request)
                && !path_prep.is_empty()
                && path_prep.iter().all(|entry| {
                    entry.get("absolute").and_then(Value::as_bool) == Some(true)
                        && entry.get("inRoots").and_then(Value::as_bool) == Some(true)
                        && entry.get("inExcluded").and_then(Value::as_bool) != Some(true)
                });
            bool_result(result)
        }
        "temporaryPaths" => {
            let platform = field_str(&request, "platform").unwrap_or("");
            let tmp = field_str(&request, "tmpdir").ok_or_else(invalid)?;
            let values = if platform == "win32" {
                vec![tmp.to_string()]
            } else {
                vec!["/tmp".to_string(), tmp.to_string()]
            };
            strings_result(dedupe(values))
        }
        "agentWriteAreas" => {
            let shared_root = field_str(&request, "sharedRoot").ok_or_else(invalid)?;
            let temp_paths = string_array(&request, "tempPaths")?;
            let agents = match request.get("agents") {
                Some(Value::Array(items)) => items,
                _ => return Err(invalid()),
            };
            let mut out = vec![shared_root.to_string()];
            out.extend(temp_paths);
            for agent in agents {
                if agent.get("access").and_then(Value::as_str) != Some("workspace") {
                    continue;
                }
                let workspace_path = agent
                    .get("workspacePath")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                out.push(workspace_path.to_string());
                out.extend(string_array(agent, "folders")?);
            }
            strings_result(dedupe(out))
        }
        "codexWritableRoots" => {
            let workspace_path = field_str(&request, "workspacePath").ok_or_else(invalid)?;
            let shared_root = field_str(&request, "sharedRoot").ok_or_else(invalid)?;
            let existing = string_array(&request, "existing")?;
            let unwritable = string_array(&request, "unwritable")?;
            let mut out = vec![workspace_path.to_string(), shared_root.to_string()];
            out.extend(
                existing
                    .into_iter()
                    .filter(|folder| !unwritable.iter().any(|candidate| candidate == folder)),
            );
            strings_result(out)
        }
        "pathNames" => {
            let path = field_str(&request, "path").ok_or_else(invalid)?;
            let windows = field_bool(&request, "windows").unwrap_or(false);
            let names: Vec<String> = if windows {
                path.split(['/', '\\']).filter(|name| !name.is_empty()).map(str::to_string).collect()
            } else {
                path.split('/').filter(|name| !name.is_empty()).map(str::to_string).collect()
            };
            strings_result(names)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workspace_sandbox_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workspace_sandbox_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
