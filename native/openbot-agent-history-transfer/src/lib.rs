use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const EVENT_PREFIX: &str = "routine-run-event:";
const EVENT_STATUSES: [&str; 6] = ["running", "needs-attention", "succeeded", "failed", "interrupted", "cancelled"];







fn is_identifier(value: &str) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= 128
}

fn parse_event(item_type: &str) -> Option<(String, String, String)> {
    let rest = item_type.strip_prefix(EVENT_PREFIX)?;
    let parts: Vec<&str> = rest.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let (status, routine_id, run_id) = (parts[0], parts[1], parts[2]);
    if !EVENT_STATUSES.contains(&status) || !is_identifier(routine_id) || !is_identifier(run_id) {
        return None;
    }
    Some((status.to_string(), routine_id.to_string(), run_id.to_string()))
}

fn build_item_type(status: &str, routine_id: &str, run_id: &str) -> Result<String, String> {
    if !is_identifier(routine_id) {
        return Err("invalidRequest".to_string());
    }
    if !is_identifier(run_id) {
        return Err("invalidRequest".to_string());
    }
    let item_type = format!("{EVENT_PREFIX}{status}:{routine_id}:{run_id}");
    if item_type.encode_utf16().count() > 128 {
        return Err("invalidRequest".to_string());
    }
    Ok(item_type)
}

fn string_map(value: &Value) -> Result<HashMap<String, String>, String> {
    let entries = value.as_array().ok_or_else(|| "invalidRequest".to_string())?;
    let mut out: HashMap<String, String> = HashMap::new();
    for entry in entries {
        let pair = entry.as_array().ok_or_else(|| "invalidRequest".to_string())?;
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let key = pair[0].as_str().ok_or_else(|| "invalidRequest".to_string())?;
        let mapped = pair[1].as_str().ok_or_else(|| "invalidRequest".to_string())?;
        out.insert(key.to_string(), mapped.to_string());
    }
    Ok(out)
}

fn with_routine_copies(
    message: &Value,
    routine_ids: &HashMap<String, String>,
    run_ids: &HashMap<String, String>,
) -> Result<Value, String> {
    let record = message.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Map::new();
    for (key, value) in record {
        if key != "routine" {
            out.insert(key.clone(), value.clone());
        }
    }
    let routine_pair = record.get("routine").and_then(Value::as_object).and_then(|routine_record| {
        let mapped = routine_record
            .get("routineId")
            .and_then(Value::as_str)
            .and_then(|old| routine_ids.get(old))
            .filter(|mapped| !mapped.is_empty())?;
        Some((routine_record.clone(), mapped.clone()))
    });
    if let Some((routine_record, new_routine_id)) = routine_pair {
        let mut new_routine = routine_record.clone();
        new_routine.insert("routineId".to_string(), Value::String(new_routine_id));
        match routine_record.get("runId") {
            Some(Value::String(old_run)) => {
                let new_run = run_ids.get(old_run).cloned().unwrap_or_else(|| old_run.to_string());
                new_routine.insert("runId".to_string(), Value::String(new_run));
            }
            Some(other) => {
                new_routine.insert("runId".to_string(), other.clone());
            }
            None => {
                new_routine.shift_remove("runId");
            }
        }
        out.insert("routine".to_string(), Value::Object(new_routine));
    }
    if let Some(item_type) = record.get("itemType").and_then(Value::as_str)
        && let Some((status, old_routine, old_run)) = parse_event(item_type)
        && let Some(new_routine) = routine_ids.get(&old_routine).filter(|mapped| !mapped.is_empty())
    {
        let new_run = run_ids.get(&old_run).cloned().unwrap_or_else(|| old_run.clone());
        let built = build_item_type(&status, new_routine, &new_run)?;
        out.insert("itemType".to_string(), Value::String(built));
    }
    Ok(Value::Object(out))
}

fn message_files(message: &Value) -> Result<Vec<Value>, String> {
    let record = message.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let mut files: Vec<Value> = Vec::new();
    match record.get("attachments") {
        None | Some(Value::Null) => {}
        Some(Value::Array(attachments)) => files.extend(attachments.iter().cloned()),
        Some(_) => return Err("invalidRequest".to_string()),
    }
    if let Some(voice) = record.get("voiceRecording").filter(|value| !value.is_null()) {
        files.push(voice.clone());
    }
    Ok(files)
}

fn ht_op_with_files(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut message = record.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let copies = record.get("copies").and_then(Value::as_object).cloned().unwrap_or_default();
    if copies.is_empty() {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Object(message));
        return Ok(Value::Object(result));
    }
    if let Some(attachments) = message.get("attachments").and_then(Value::as_array).cloned() {
        let replaced: Vec<Value> = attachments
            .iter()
            .map(|attachment| {
                let id = attachment.get("id").and_then(Value::as_str).unwrap_or("");
                copies.get(id).cloned().unwrap_or_else(|| attachment.clone())
            })
            .collect();
        message.insert("attachments".to_string(), Value::Array(replaced));
    }
    if let Some(voice) = message.get("voiceRecording").cloned() {
        let id = voice.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let replacement = copies.get(&id).cloned().unwrap_or(voice);
        message.insert("voiceRecording".to_string(), replacement);
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(message));
    Ok(Value::Object(result))
}

fn ht_op_imported_messages(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let items = record.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for item in &items {
        let Some(copy) = item.get("copy").and_then(Value::as_object) else {
            continue;
        };
        let mut cleaned = copy.clone();
        cleaned.remove("exchange");
        cleaned.remove("senderAgentId");
        if copy.get("status").and_then(Value::as_str) == Some("streaming") {
            cleaned.insert("status".to_string(), Value::String("interrupted".to_string()));
        }
        if let Some(sender) = item.get("senderMapped").and_then(Value::as_str) {
            if !sender.is_empty() {
                cleaned.insert("senderAgentId".to_string(), Value::String(sender.to_string()));
            }
        }
        out.push(Value::Object(cleaned));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn aht_op_read_threads_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let include_main = flag("mainThreadIdPresent") && record.get("mainMessagesCount").and_then(Value::as_f64).unwrap_or(0.0) > 0.0;
    let mut out = Map::new();
    out.insert("includeMain".to_string(), Value::Bool(include_main));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "readThreadsDecision" => {
            let outcome = aht_op_read_threads_decision(&request)?;
            if let Some(entry) = outcome.as_object() {
                for (key, value) in entry.iter() {
                    result.insert(key.clone(), value.clone());
                }
            }
        }
        "importedMessages" => {
            let outcome = ht_op_imported_messages(&request)?;
            if let Some(entry) = outcome.as_object() {
                for (key, value) in entry.iter() {
                    result.insert(key.clone(), value.clone());
                }
            }
        }
        "withFiles" => {
            let outcome = ht_op_with_files(&request)?;
            if let Some(entry) = outcome.as_object() {
                for (key, value) in entry.iter() {
                    result.insert(key.clone(), value.clone());
                }
            }
        }
        "withRoutineCopies" => {
            let message = record.get("message").ok_or_else(|| "invalidRequest".to_string())?;
            let routine_ids = string_map(record.get("routineIds").ok_or_else(|| "invalidRequest".to_string())?)?;
            let run_ids = string_map(record.get("runIds").ok_or_else(|| "invalidRequest".to_string())?)?;
            result.insert("message".to_string(), with_routine_copies(message, &routine_ids, &run_ids)?);
        }
        "messageFiles" => {
            let message = record.get("message").ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("files".to_string(), Value::Array(message_files(message)?));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_history_transfer_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_history_transfer_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
