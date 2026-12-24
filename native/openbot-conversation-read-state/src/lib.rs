use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn counts_as_unread(
    item_type: Option<&str>,
    excluded_types: &[String],
    excluded_prefixes: &[String],
) -> bool {
    match item_type {
        None => true,
        Some(text) => {
            !excluded_types.iter().any(|excluded| excluded == text)
                && !excluded_prefixes
                    .iter()
                    .any(|prefix| text.starts_with(prefix.as_str()))
        }
    }
}

fn cursor_value(request: &Map<String, Value>, missing_as_value: bool) -> Result<Value, String> {
    let present = request
        .get("rowPresent")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if !present {
        let mut out = Map::new();
        if missing_as_value {
            out.insert("state".to_string(), Value::String("value".to_string()));
            out.insert("value".to_string(), Value::Null);
        } else {
            out.insert("state".to_string(), Value::String("missing".to_string()));
            out.insert("value".to_string(), Value::Null);
        }
        return Ok(Value::Object(out));
    }
    let row = request
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let value = match row.get("through_message_id") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut out = Map::new();
    out.insert("state".to_string(), Value::String("value".to_string()));
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn order_key_value(request: &Map<String, Value>) -> Result<Value, String> {
    let present = request
        .get("rowPresent")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Map::new();
    if !present {
        out.insert("state".to_string(), Value::String("missing".to_string()));
        return Ok(Value::Object(out));
    }
    let row = request
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let text = |key: &str| match row.get(key) {
        Some(Value::String(value)) => Ok(Value::String(value.clone())),
        _ => Err("invalidRequest".to_string()),
    };
    let number = |key: &str| match row.get(key) {
        Some(Value::Number(value)) => Ok(Value::Number(value.clone())),
        _ => Err("invalidRequest".to_string()),
    };
    let key = vec![
        text("group_start")?,
        number("group_first")?,
        text("group_id")?,
        number("turn_rank")?,
        text("created_at")?,
        number("ordinal")?,
        text("message_id")?,
    ];
    out.insert("state".to_string(), Value::String("value".to_string()));
    out.insert("key".to_string(), Value::Array(key));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("storedCursor") => return cursor_value(record, false),
        Some("migrationCursor") => return cursor_value(record, true),
        Some("messageOrderKey") => return order_key_value(record),
        Some("stateFromSnapshot") => {}
        _ => return Err("invalidRequest".to_string()),
    }
    let through = match record.get("throughMessageId") {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        Some(Value::Null) => None,
        _ => return Err("invalidRequest".to_string()),
    };
    let messages = record
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let excluded_types = string_list(record, "excludedTypes")?;
    let excluded_prefixes = string_list(record, "excludedPrefixes")?;
    let through_index = match &through {
        Some(id) => messages.iter().position(|item| {
            item.as_object()
                .is_some_and(|object| object.get("id").and_then(Value::as_str) == Some(id.as_str()))
        }),
        None => None,
    };
    let start = through_index.map_or(0, |index| index + 1);
    let mut unread_count = 0u64;
    let mut first_unread: Option<String> = None;
    for item in messages.iter().skip(start) {
        let object = item.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let author = object
            .get("author")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let item_type = match object.get("itemType") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.as_str()),
            Some(_) => return Err("invalidRequest".to_string()),
        };
        if author != "user" && counts_as_unread(item_type, &excluded_types, &excluded_prefixes) {
            unread_count += 1;
            if first_unread.is_none() {
                first_unread = Some(id.to_string());
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "unreadCount".to_string(),
        Value::Number(serde_json::Number::from(unread_count)),
    );
    out.insert(
        "firstUnreadMessageId".to_string(),
        match first_unread {
            Some(id) => Value::String(id),
            None => Value::Null,
        },
    );
    out.insert(
        "throughMessageId".to_string(),
        match record.get("throughMessageId") {
            Some(value) => value.clone(),
            None => Value::Null,
        },
    );
    Ok(Value::Object(out))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_read_state_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_read_state_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
