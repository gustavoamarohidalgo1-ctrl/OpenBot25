use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const RECENT_MESSAGES: usize = 200;
const THREAD_ENTRIES: usize = 2_000;
const PRECEDING_MESSAGES: usize = 10;
const PRECEDING_WINDOW_MS: f64 = 900_000.0;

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

fn finite_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn parse_num_id(text: &str) -> Result<f64, String> {
    if text.is_empty() {
        return Err(invalid());
    }
    let value: f64 = text.parse().map_err(|_| invalid())?;
    if !value.is_finite() {
        return Err(invalid());
    }
    Ok(value)
}

fn numeric_ids(parent: &Value, name: &str) -> Result<Vec<(String, f64)>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let id = string_field(item, "id")?;
        out.push((id.clone(), parse_num_id(&id)?));
    }
    Ok(out)
}

fn keep_recent(request: &Value) -> Result<Value, String> {
    let entries = numeric_ids(request, "entries")?;
    let new_id = string_field(request, "newId")?;
    let new_num = parse_num_id(&new_id)?;
    let duplicate = entries.iter().any(|(id, _)| id == &new_id);
    if duplicate {
        let mut result = Map::new();
        result.insert("keep".to_string(), Value::Bool(false));
        result.insert("order".to_string(), Value::Array(vec![]));
        result.insert("shifted".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    }
    let mut sorted: Vec<(String, f64)> = entries.clone();
    sorted.push((new_id.clone(), new_num));
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let shifted = sorted.len() > RECENT_MESSAGES;
    if shifted {
        sorted.remove(0);
    }
    let order: Vec<Value> = sorted
        .into_iter()
        .map(|(id, _)| Value::String(id))
        .collect();
    let mut result = Map::new();
    result.insert("keep".to_string(), Value::Bool(true));
    result.insert("order".to_string(), Value::Array(order));
    result.insert("shifted".to_string(), Value::Bool(shifted));
    Ok(Value::Object(result))
}

fn thread_evictions(request: &Value) -> Result<Value, String> {
    let keys = match request.get("keys") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let new_key = string_field(request, "newKey")?;
    let mut existing: Vec<String> = Vec::new();
    for item in &keys {
        match item {
            Value::String(text) => existing.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    existing.retain(|key| key != &new_key);
    existing.push(new_key);
    let mut evict: Vec<Value> = Vec::new();
    while existing.len() > THREAD_ENTRIES {
        let oldest = existing.remove(0);
        evict.push(Value::String(oldest));
    }
    let mut result = Map::new();
    result.insert("evict".to_string(), Value::Array(evict));
    Ok(Value::Object(result))
}

fn chat_key(request: &Value) -> Result<Value, String> {
    let bot_id = string_field(request, "botId")?;
    let chat_id = string_field(request, "chatId")?;
    let mut result = Map::new();
    result.insert(
        "key".to_string(),
        Value::String(format!("{bot_id}:{chat_id}")),
    );
    Ok(Value::Object(result))
}

struct HistoryEntry {
    id_num: f64,
    sent_ms: f64,
    thread_key: String,
}

fn history_entries(request: &Value) -> Result<Vec<HistoryEntry>, String> {
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let id = string_field(item, "id")?;
        out.push(HistoryEntry {
            id_num: parse_num_id(&id)?,
            sent_ms: finite_field(item, "sentMs")?,
            thread_key: string_field(item, "threadKey")?,
        });
    }
    Ok(out)
}

fn history_indices(request: &Value) -> Result<Value, String> {
    let entries = history_entries(request)?;
    let thread_key = string_field(request, "threadKey")?;
    let before_id = string_field(request, "beforeId")?;
    let after_id = nullable_string_field(request, "afterId")?;
    let before_num = parse_num_id(&before_id)?;
    let after_num = match after_id.as_deref() {
        Some(text) => Some(parse_num_id(text)?),
        None => None,
    };
    let preceding = thread_key == before_id;
    let since = if preceding {
        let first_sent = entries
            .iter()
            .find(|entry| entry.id_num == before_num)
            .map(|entry| entry.sent_ms)
            .unwrap_or(finite_field(request, "nowMs")?);
        first_sent - PRECEDING_WINDOW_MS
    } else {
        f64::NEG_INFINITY
    };
    let mut kept: Vec<usize> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let in_id_window =
            entry.id_num < before_num && after_num.is_none_or(|after| entry.id_num > after);
        if !in_id_window {
            continue;
        }
        if preceding {
            if entry.sent_ms >= since {
                kept.push(index);
            }
        } else if entry.thread_key == thread_key {
            kept.push(index);
        }
    }
    if preceding && kept.len() > PRECEDING_MESSAGES {
        kept = kept[kept.len() - PRECEDING_MESSAGES..].to_vec();
    }
    let mut result = Map::new();
    result.insert(
        "indices".to_string(),
        Value::Array(kept.into_iter().map(|i| Value::from(i as u64)).collect()),
    );
    Ok(Value::Object(result))
}

fn tc_op_recent_from_recent(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let thread_key = record
        .get("threadKey")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0);
    let items = record
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kept: Vec<Value> = Vec::new();
    for item in &items {
        let matches = item.get("matches") == Some(&Value::Bool(true));
        let own_key = item.get("threadKey").and_then(Value::as_str);
        let key_ok = match &thread_key {
            None => true,
            Some(wanted) => own_key == Some(wanted.as_str()),
        };
        if key_ok
            && matches
            && let Some(entry) = item.get("entry").and_then(Value::as_object)
        {
            let mut copy = entry.clone();
            copy.remove("threadKey");
            kept.push(Value::Object(copy));
        }
    }
    let start = if limit == 0 {
        0
    } else if limit > 0 {
        (kept.len() as i64 - limit).max(0) as usize
    } else {
        usize::try_from(limit.unsigned_abs()).unwrap_or(usize::MAX)
    };
    let sliced: Vec<Value> = kept.into_iter().skip(start).collect();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(sliced));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "telegramRecentFromRecent" => tc_op_recent_from_recent(&request),
        "keepRecent" => keep_recent(&request),
        "threadEvictions" => thread_evictions(&request),
        "chatKey" => chat_key(&request),
        "historyIndices" => history_indices(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_telegram_chats_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_telegram_chats_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
