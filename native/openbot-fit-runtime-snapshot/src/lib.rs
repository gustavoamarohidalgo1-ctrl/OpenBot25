use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn pending_truncate(prompts: &[Value], approvals: &[Value]) -> Value {
    let mapped_prompts: Vec<Value> = prompts
        .iter()
        .map(|prompt| match prompt.as_object() {
            Some(record) => {
                let mut copy = record.clone();
                if let Some(Value::Array(questions)) = record.get("questions").cloned() {
                    let mapped_questions = questions
                        .iter()
                        .map(|question| match question.as_object() {
                            Some(qrecord) => {
                                let mut qcopy = qrecord.clone();
                                if let Some(header) = qrecord.get("header").and_then(Value::as_str) {
                                    qcopy.insert(
                                        "header".to_string(),
                                        Value::String(slice_chars(header, 40)),
                                    );
                                }
                                if let Some(text) = qrecord.get("question").and_then(Value::as_str) {
                                    qcopy.insert(
                                        "question".to_string(),
                                        Value::String(slice_chars(text, 80)),
                                    );
                                }
                                let options = match qrecord.get("options") {
                                    Some(Value::Array(items)) => Value::Array(
                                        items
                                            .iter()
                                            .map(|option| match option.as_object() {
                                                Some(orecord) => {
                                                    let mut ocopy = orecord.clone();
                                                    ocopy.insert(
                                                        "description".to_string(),
                                                        Value::String(String::new()),
                                                    );
                                                    Value::Object(ocopy)
                                                }
                                                None => option.clone(),
                                            })
                                            .collect::<Vec<Value>>(),
                                    ),
                                    _ => Value::Null,
                                };
                                qcopy.insert("options".to_string(), options);
                                Value::Object(qcopy)
                            }
                            None => question.clone(),
                        })
                        .collect::<Vec<Value>>();
                    copy.insert("questions".to_string(), Value::Array(mapped_questions));
                }
                Value::Object(copy)
            }
            None => prompt.clone(),
        })
        .collect();
    let mapped_approvals: Vec<Value> = approvals
        .iter()
        .map(|approval| match approval.as_object() {
            Some(record) => {
                let mut copy = record.clone();
                copy.insert("truncated".to_string(), Value::Bool(true));
                for key in ["command", "cwd", "reason", "grantRoot"] {
                    let sliced = match record.get(key).and_then(Value::as_str) {
                        Some(text) => Value::String(slice_chars(text, 80)),
                        None => Value::Null,
                    };
                    copy.insert(key.to_string(), sliced);
                }
                let permissions = match record.get("permissions") {
                    Some(Value::Object(perms)) => {
                        let mut cleaned = Map::new();
                        let mut fs = Map::new();
                        fs.insert("read".to_string(), Value::Array(Vec::new()));
                        fs.insert("write".to_string(), Value::Array(Vec::new()));
                        cleaned.insert("fileSystem".to_string(), Value::Object(fs));
                        cleaned.insert(
                            "network".to_string(),
                            perms.get("network").cloned().unwrap_or(Value::Null),
                        );
                        Value::Object(cleaned)
                    }
                    _ => Value::Null,
                };
                copy.insert("permissions".to_string(), permissions);
                Value::Object(copy)
            }
            None => approval.clone(),
        })
        .collect();
    let mut out = Map::new();
    out.insert("prompts".to_string(), Value::Array(mapped_prompts));
    out.insert("approvals".to_string(), Value::Array(mapped_approvals));
    Value::Object(out)
}

fn byte_len(snapshot: &Map<String, Value>) -> usize {
    let mut wrapped = Map::new();
    wrapped.insert("type".to_string(), Value::String("runtime-snapshot".to_string()));
    wrapped.insert("snapshot".to_string(), Value::Object(snapshot.clone()));
    serde_json::to_string(&Value::Object(wrapped))
        .map(|text| text.len())
        .unwrap_or(0)
}

fn slice_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn string_array(snapshot: &Map<String, Value>, key: &str) -> Vec<Value> {
    snapshot
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn fit_snapshot(input: &Map<String, Value>, limit: f64) -> Result<Value, String> {
    let cap = limit.max(0.0) as usize;
    let mut snapshot = input.clone();
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    let clear_if_present = |snapshot: &mut Map<String, Value>, key: &str| {
        if let Some(Value::Array(items)) = snapshot.get(key)
            && !items.is_empty()
        {
            snapshot.insert(key.to_string(), Value::Array(Vec::new()));
        }
    };
    clear_if_present(&mut snapshot, "threadContextStates");
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    clear_if_present(&mut snapshot, "contextStates");
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    if let Some(Value::Array(agents)) = snapshot.get("agents").cloned() {
        let cleared = agents
            .iter()
            .map(|agent| match agent.as_object() {
                Some(record) => {
                    let mut copy = record.clone();
                    copy.insert("preview".to_string(), Value::String(String::new()));
                    copy.insert("avatarUrl".to_string(), Value::Null);
                    Value::Object(copy)
                }
                None => agent.clone(),
            })
            .collect::<Vec<Value>>();
        snapshot.insert("agents".to_string(), Value::Array(cleared));
    }
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    snapshot.insert("work".to_string(), Value::Array(Vec::new()));
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    if let Some(Value::Array(messages)) = snapshot.get("latestMessages").cloned() {
        let cleared = messages
            .iter()
            .map(|message| match message.as_object() {
                Some(record) => {
                    let mut copy = record.clone();
                    copy.insert("text".to_string(), Value::String(String::new()));
                    Value::Object(copy)
                }
                None => message.clone(),
            })
            .collect::<Vec<Value>>();
        snapshot.insert("latestMessages".to_string(), Value::Array(cleared));
    }
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    if let Some(Value::Array(prompts)) = snapshot.get("pendingPrompts").cloned() {
        let mapped = prompts
            .iter()
            .map(|prompt| match prompt.as_object() {
                Some(record) => {
                    let mut copy = record.clone();
                    if let Some(Value::Array(questions)) = record.get("questions").cloned() {
                        let mapped_questions = questions
                            .iter()
                            .map(|question| match question.as_object() {
                                Some(qrecord) => {
                                    let mut qcopy = qrecord.clone();
                                    if let Some(header) = qrecord.get("header").and_then(Value::as_str) {
                                        qcopy.insert(
                                            "header".to_string(),
                                            Value::String(slice_chars(header, 40)),
                                        );
                                    }
                                    if let Some(text) = qrecord.get("question").and_then(Value::as_str) {
                                        qcopy.insert(
                                            "question".to_string(),
                                            Value::String(slice_chars(text, 80)),
                                        );
                                    }
                                    let options = match qrecord.get("options") {
                                        Some(Value::Array(items)) => Value::Array(
                                            items
                                                .iter()
                                                .map(|option| match option.as_object() {
                                                    Some(orecord) => {
                                                        let mut ocopy = orecord.clone();
                                                        ocopy.insert(
                                                            "description".to_string(),
                                                            Value::String(String::new()),
                                                        );
                                                        Value::Object(ocopy)
                                                    }
                                                    None => option.clone(),
                                                })
                                                .collect::<Vec<Value>>(),
                                        ),
                                        _ => Value::Null,
                                    };
                                    qcopy.insert("options".to_string(), options);
                                    Value::Object(qcopy)
                                }
                                None => question.clone(),
                            })
                            .collect::<Vec<Value>>();
                        copy.insert("questions".to_string(), Value::Array(mapped_questions));
                    }
                    Value::Object(copy)
                }
                None => prompt.clone(),
            })
            .collect::<Vec<Value>>();
        snapshot.insert("pendingPrompts".to_string(), Value::Array(mapped));
    }
    if let Some(Value::Array(approvals)) = snapshot.get("pendingApprovals").cloned() {
        let mapped = approvals
            .iter()
            .map(|approval| match approval.as_object() {
                Some(record) => {
                    let mut copy = record.clone();
                    copy.insert("truncated".to_string(), Value::Bool(true));
                    for key in ["command", "cwd", "reason", "grantRoot"] {
                        let sliced = match record.get(key).and_then(Value::as_str) {
                            Some(text) => Value::String(slice_chars(text, 80)),
                            None => Value::Null,
                        };
                        copy.insert(key.to_string(), sliced);
                    }
                    let permissions = match record.get("permissions") {
                        Some(Value::Object(perms)) => {
                            let mut cleaned = Map::new();
                            let mut fs = Map::new();
                            fs.insert("read".to_string(), Value::Array(Vec::new()));
                            fs.insert("write".to_string(), Value::Array(Vec::new()));
                            cleaned.insert("fileSystem".to_string(), Value::Object(fs));
                            cleaned.insert(
                                "network".to_string(),
                                perms.get("network").cloned().unwrap_or(Value::Null),
                            );
                            Value::Object(cleaned)
                        }
                        _ => Value::Null,
                    };
                    copy.insert("permissions".to_string(), permissions);
                    Value::Object(copy)
                }
                None => approval.clone(),
            })
            .collect::<Vec<Value>>();
        snapshot.insert("pendingApprovals".to_string(), Value::Array(mapped));
    }
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    loop {
        let prompts = string_array(&snapshot, "pendingPrompts");
        let approvals = string_array(&snapshot, "pendingApprovals");
        let takeovers = string_array(&snapshot, "pendingBrowserTakeovers");
        if byte_len(&snapshot) <= cap || prompts.len() + approvals.len() + takeovers.len() == 0 {
            break;
        }
        snapshot.insert("attentionComplete".to_string(), Value::Bool(false));
        if !takeovers.is_empty() {
            let mut trimmed = takeovers;
            trimmed.pop();
            snapshot.insert("pendingBrowserTakeovers".to_string(), Value::Array(trimmed));
        } else if !approvals.is_empty() {
            let mut trimmed = approvals;
            trimmed.pop();
            snapshot.insert("pendingApprovals".to_string(), Value::Array(trimmed));
        } else {
            let mut trimmed = prompts;
            trimmed.pop();
            snapshot.insert("pendingPrompts".to_string(), Value::Array(trimmed));
        }
    }
    if byte_len(&snapshot) <= cap {
        return Ok(Value::Object(snapshot));
    }
    if let Some(Value::Array(agents)) = snapshot.get("agents").cloned() {
        let mapped = agents
            .iter()
            .map(|agent| match agent.as_object() {
                Some(record) => {
                    let mut copy = record.clone();
                    if let Some(name) = record.get("name").and_then(Value::as_str) {
                        copy.insert("name".to_string(), Value::String(slice_chars(name, 40)));
                    }
                    copy.insert("preview".to_string(), Value::String(String::new()));
                    if let Some(id) = record.get("id").cloned() {
                        copy.insert("avatarSeed".to_string(), id);
                    }
                    copy.insert("avatarUrl".to_string(), Value::Null);
                    Value::Object(copy)
                }
                None => agent.clone(),
            })
            .collect::<Vec<Value>>();
        snapshot.insert("agents".to_string(), Value::Array(mapped));
    }
    Ok(Value::Object(snapshot))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "fitRuntimeSnapshotAll" => {
            let snapshot = request
                .get("snapshot")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(fit_snapshot(snapshot, limit)?)
        }
        "runtimeSnapshotBytesAll" => {
            let snapshot = request
                .get("snapshot")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(byte_len(snapshot) as i64));
            Ok(Value::Object(result))
        }
        "pendingTruncateAll" => {
            let prompts = request
                .get("prompts")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let approvals = request
                .get("approvals")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let truncated = pending_truncate(prompts, approvals);
            let mut result = Map::new();
            result.insert("value".to_string(), truncated);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_fit_runtime_snapshot_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_fit_runtime_snapshot_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
