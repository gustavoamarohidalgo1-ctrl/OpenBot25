use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const RECENT_MESSAGES: usize = 200;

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

fn int_field(parent: &Value, name: &str) -> Result<i64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => number
            .as_i64()
            .filter(|value| (-9_007_199_254_740_991..=9_007_199_254_740_991).contains(value))
            .ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn trimmed_name(request: &Value) -> Result<Value, String> {
    let name = nullable_string_field(request, "name")?;
    let value = match name {
        None => Value::Null,
        Some(text) => {
            let trimmed = trim_js_ascii(&text);
            if trimmed.is_empty() {
                Value::Null
            } else {
                Value::String(trimmed.chars().take(256).collect())
            }
        }
    };
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn recent_keep(request: &Value) -> Result<Value, String> {
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let new_id = string_field(request, "newId")?;
    let new_chat = string_field(request, "newChatJid")?;
    let mut duplicate = false;
    for item in raw {
        let id = string_field(item, "id")?;
        let chat = string_field(item, "chatJid")?;
        if id == new_id && chat == new_chat {
            duplicate = true;
        }
    }
    let keep = !duplicate;
    let shifted = keep && raw.len() + 1 > RECENT_MESSAGES;
    let mut result = Map::new();
    result.insert("keep".to_string(), Value::Bool(keep));
    result.insert("shifted".to_string(), Value::Bool(shifted));
    Ok(Value::Object(result))
}

fn history_indices(request: &Value) -> Result<Value, String> {
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let chat_jid = string_field(request, "chatJid")?;
    let thread_key = string_field(request, "threadKey")?;
    let after_id = nullable_string_field(request, "afterId")?;
    let before_id = string_field(request, "beforeId")?;
    let mut conversation: Vec<(usize, String)> = Vec::new();
    for (index, item) in raw.iter().enumerate() {
        let chat = string_field(item, "chatJid")?;
        let thread = string_field(item, "threadKey")?;
        if chat == chat_jid && thread == thread_key {
            conversation.push((index, string_field(item, "id")?));
        }
    }
    let end_rel: Option<usize> = conversation.iter().position(|(_, id)| id == &before_id);
    let start_rel: i64 = match after_id.as_deref() {
        None => -1,
        Some(after) => conversation
            .iter()
            .position(|(_, id)| id == after)
            .map_or(-1, |position| position as i64),
    };
    let from_rel = (start_rel + 1).max(0) as usize;
    let to_rel = end_rel.unwrap_or(conversation.len());
    let mut indices: Vec<Value> = Vec::new();
    if from_rel < to_rel && from_rel < conversation.len() {
        for (absolute, _) in &conversation[from_rel..to_rel.min(conversation.len())] {
            indices.push(Value::from(*absolute as u64));
        }
    }
    let mut result = Map::new();
    result.insert("indices".to_string(), Value::Array(indices));
    Ok(Value::Object(result))
}

fn recent_indices(request: &Value) -> Result<Value, String> {
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let chat_jid = string_field(request, "chatJid")?;
    let thread_key = nullable_string_field(request, "threadKey")?;
    let limit = int_field(request, "limit")?;
    let mut filtered: Vec<usize> = Vec::new();
    for (index, item) in raw.iter().enumerate() {
        let chat = string_field(item, "chatJid")?;
        let thread = string_field(item, "threadKey")?;
        let filter_match = bool_field(item, "filterMatch")?;
        let thread_ok = thread_key.is_none() || thread_key.as_deref() == Some(thread.as_str());
        if chat == chat_jid && thread_ok && filter_match {
            filtered.push(index);
        }
    }
    let len = filtered.len() as i64;
    let start_arg = -limit;
    let actual = if start_arg >= 0 {
        start_arg.min(len)
    } else {
        (len + start_arg).max(0)
    } as usize;
    let indices: Vec<Value> = filtered[actual..]
        .iter()
        .map(|index| Value::from(*index as u64))
        .collect();
    let mut result = Map::new();
    result.insert("indices".to_string(), Value::Array(indices));
    Ok(Value::Object(result))
}

fn map_evictions(request: &Value) -> Result<Value, String> {
    let raw = match request.get("keys") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let new_key = string_field(request, "newKey")?;
    let cap = int_field(request, "cap")?;
    if cap < 0 {
        return Err(invalid());
    }
    let cap_usize = cap as usize;
    let mut existing: Vec<String> = Vec::new();
    for item in raw {
        match item {
            Value::String(text) => existing.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    existing.retain(|key| key != &new_key);
    existing.push(new_key);
    let mut evict: Vec<Value> = Vec::new();
    while existing.len() > cap_usize {
        let oldest = existing.remove(0);
        evict.push(Value::String(oldest));
    }
    let mut result = Map::new();
    result.insert("evict".to_string(), Value::Array(evict));
    Ok(Value::Object(result))
}

fn match_index(request: &Value) -> Result<Value, String> {
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let chat_jid = string_field(request, "chatJid")?;
    let message_id = string_field(request, "messageId")?;
    let author_id = string_field(request, "authorId")?;
    let mut found: i64 = -1;
    for (index, item) in raw.iter().enumerate() {
        let id = string_field(item, "id")?;
        let chat = string_field(item, "chatJid")?;
        let author = string_field(item, "authorId")?;
        if id == message_id && chat == chat_jid && author == author_id {
            found = index as i64;
            break;
        }
    }
    let mut result = Map::new();
    result.insert("index".to_string(), Value::from(found));
    Ok(Value::Object(result))
}

fn latest_menu_index(request: &Value) -> Result<Value, String> {
    let raw = match request.get("menus") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let chat_jid = string_field(request, "chatJid")?;
    let thread_key = string_field(request, "threadKey")?;
    let mut found: i64 = -1;
    for (index, item) in raw.iter().enumerate() {
        let chat = string_field(item, "chatJid")?;
        let thread = string_field(item, "threadKey")?;
        if chat == chat_jid && thread == thread_key {
            found = index as i64;
        }
    }
    let mut result = Map::new();
    result.insert("index".to_string(), Value::from(found));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "trimmedName" => trimmed_name(&request),
        "recentKeep" => recent_keep(&request),
        "historyIndices" => history_indices(&request),
        "recentIndices" => recent_indices(&request),
        "mapEvictions" => map_evictions(&request),
        "matchIndex" => match_index(&request),
        "latestMenuIndex" => latest_menu_index(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_chats_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_chats_next(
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
