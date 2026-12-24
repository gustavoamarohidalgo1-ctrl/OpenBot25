use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn copy_branch_messages(request: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let messages = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let files = request.get("files").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let new_ids = request.get("newIds").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    if new_ids.len() != messages.len() {
        return Err("invalidRequest".to_string());
    }
    let mut file_map: HashMap<String, Value> = HashMap::new();
    for entry in files {
        let pair = entry.as_array().ok_or_else(|| "invalidRequest".to_string())?;
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let key = pair[0].as_str().ok_or_else(|| "invalidRequest".to_string())?;
        file_map.insert(key.to_string(), pair[1].clone());
    }
    let mut id_map: HashMap<String, String> = HashMap::new();
    for (message, new_id) in messages.iter().zip(new_ids.iter()) {
        let record = message.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = record.get("id").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        let replacement = new_id.as_str().ok_or_else(|| "invalidRequest".to_string())?;
        id_map.insert(id.to_string(), replacement.to_string());
    }
    let replace_file = |attachment: &Value| -> Result<Value, String> {
        let record = attachment.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = record.get("id").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        Ok(file_map.get(id).cloned().unwrap_or_else(|| attachment.clone()))
    };
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let record = message.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = record.get("id").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        let mut copy = Map::new();
        for (key, value) in record {
            if !matches!(key.as_str(), "delivery" | "reaction" | "reactions" | "replyToMessageId") {
                copy.insert(key.clone(), value.clone());
            }
        }
        copy.insert("id".to_string(), Value::String(id_map.get(id).cloned().unwrap_or_else(|| id.to_string())));
        if let Some(reply_to) = record.get("replyToMessageId").and_then(Value::as_str).filter(|item| !item.is_empty())
            && let Some(mapped) = id_map.get(reply_to)
        {
            copy.insert("replyToMessageId".to_string(), Value::String(mapped.clone()));
        }
        if let Some(Value::Array(attachments)) = record.get("attachments") {
            let mut mapped = Vec::new();
            for attachment in attachments {
                mapped.push(replace_file(attachment)?);
            }
            copy.insert("attachments".to_string(), Value::Array(mapped));
        }
        if let Some(voice) = record.get("voiceRecording").filter(|value| !value.is_null()) {
            copy.insert("voiceRecording".to_string(), replace_file(voice)?);
        }
        out.push(Value::Object(copy));
    }
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) != Some("copyBranchMessages") {
        return Err("invalidRequest".to_string());
    }
    let mut result = Map::new();
    result.insert("messages".to_string(), Value::Array(copy_branch_messages(record)?));
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_copy_branch_messages_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_copy_branch_messages_next(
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
