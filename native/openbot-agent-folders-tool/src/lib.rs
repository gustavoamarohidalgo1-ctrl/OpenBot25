use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn str_array(request: &Value, key: &str) -> Result<Vec<String>, String> {
    let values = request.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "coverageReason" => {
            let reason = request.get("reason").and_then(Value::as_str).unwrap_or("");
            let value = match reason {
                "already-added" => "The agent already has this folder.".to_string(),
                "in-workspace" => {
                    "It is in the agent's workspace, which the agent can already change.".to_string()
                }
                "in-shared" => {
                    "It is in the shared folder, which all agents can already change.".to_string()
                }
                "in-folder" => {
                    let folder = request.get("folder").and_then(Value::as_str).ok_or_else(invalid)?;
                    format!("It is in {folder}, which the agent already has.")
                }
                _ => return Err(invalid()),
            };
            string_result(&value)
        }
        "refusalReason" => {
            let refusal = request.get("refusal").and_then(Value::as_str).unwrap_or("");
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            let value = match refusal {
                "missing" => "No folder is at this path on the computer that runs OpenBot.".to_string(),
                "protected" => "It holds OpenBot data or the files of other agents.".to_string(),
                "limit" => format!("An agent can have at most {limit} folders."),
                _ => return Err(invalid()),
            };
            string_result(&value)
        }
        "requestRefusal" => {
            let by_person = request.get("requestedByPerson").and_then(Value::as_bool).unwrap_or(false);
            let can_admin = request
                .get("requestersCanAdminister")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let value = if by_person {
                None
            } else if can_admin {
                Some(
                    "Only a person's message, in your OpenBot chat or a thread they opened, can give an agent folders. Tell the user that they can add them in the agent's settings, Folders."
                        .to_string(),
                )
            } else {
                Some(
                    "A server member who is not an owner or admin sent this request. Only an owner or admin can give an agent folders. Tell the user to ask an owner or admin of the server."
                        .to_string(),
                )
            };
            nullable_result(value)
        }
        "folderNote" => {
            let outcome = request.get("outcome").and_then(Value::as_str).unwrap_or("");
            if outcome != "covered" && outcome != "refused" {
                let mut result = Map::new();
                result.insert("note".to_string(), Value::Null);
                return Ok(Value::Object(result));
            }
            let path = request.get("path").and_then(Value::as_str).ok_or_else(invalid)?;
            let reason = request.get("reason").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut note = Map::new();
            note.insert("path".to_string(), Value::String(path.to_string()));
            note.insert("outcome".to_string(), Value::String(outcome.to_string()));
            note.insert("reason".to_string(), Value::String(reason.to_string()));
            let mut result = Map::new();
            result.insert("note".to_string(), Value::Object(note));
            Ok(Value::Object(result))
        }
        "grantFiltered" => {
            let added = str_array(&request, "added")?;
            let replaced = str_array(&request, "replaced")?;
            let kept_added: Vec<Value> = added
                .iter()
                .filter(|path| !replaced.contains(path))
                .cloned()
                .map(Value::String)
                .collect();
            let kept_replaced: Vec<Value> = replaced
                .iter()
                .filter(|path| !added.contains(path))
                .cloned()
                .map(Value::String)
                .collect();
            let mut result = Map::new();
            result.insert("added".to_string(), Value::Array(kept_added));
            result.insert("replaced".to_string(), Value::Array(kept_replaced));
            Ok(Value::Object(result))
        }
        "refusedMessage" => {
            let notes = request.get("notes").and_then(Value::as_array).ok_or_else(invalid)?;
            let joined = notes
                .iter()
                .map(|note| {
                    let path = note.get("path").and_then(Value::as_str).ok_or_else(invalid)?;
                    let reason = note.get("reason").and_then(Value::as_str).ok_or_else(invalid)?;
                    Ok::<String, String>(format!("{path}: {reason}"))
                })
                .collect::<Result<Vec<_>, _>>()?
                .join(" ");
            string_result(&format!("Nothing changed. {joined} Remove these folders and retry."))
        }
        "readyPaths" => {
            let outcomes = request.get("outcomes").and_then(Value::as_array).ok_or_else(invalid)?;
            let ready: Vec<Value> = outcomes
                .iter()
                .filter_map(|check| {
                    if check.get("outcome").and_then(Value::as_str) == Some("ready") {
                        check.get("path").and_then(Value::as_str).map(|path| Value::String(path.to_string()))
                    } else {
                        None
                    }
                })
                .collect();
            let mut result = Map::new();
            result.insert("paths".to_string(), Value::Array(ready));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_folders_tool_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_folders_tool_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
