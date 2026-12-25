use crate::failure::{Failure, Outcome};
use crate::js_text::utf16_len;
use crate::lone_surrogates::{stored_json, without_lone_surrogates};
use crate::reading::contracts::has_valid_blocks;
use crate::reading::json::{Json, Record};
use crate::reading::message_rules::{ROUTINE_NAME_LIMIT, is_message, is_turn_trace};
use crate::reading::unavailable;
use rusqlite::Connection;
use serde_json::{Map, Value};

const PAGE_DEPTH: usize = 125;
const LEGACY_MESSAGE_KEYS: [(&str, &str); 4] = [
    ("botId", "agentId"),
    ("recipientBotId", "recipientAgentId"),
    ("recipientBotIds", "recipientAgentIds"),
    ("senderBotId", "senderAgentId"),
];

fn to_current_keys(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(to_current_keys).collect()),
        Value::Object(record) => {
            let mut result = Map::new();
            for (key, entry) in record {
                let current = LEGACY_MESSAGE_KEYS
                    .iter()
                    .find(|(legacy, _)| *legacy == key.as_str())
                    .map(|(_, renamed)| *renamed)
                    .unwrap_or(key.as_str());
                if current != key.as_str() && record.contains_key(current) {
                    continue;
                }
                let converted = if key == "kind" && entry == &Value::String("bot".to_string()) {
                    Value::String("agent".to_string())
                } else {
                    to_current_keys(entry)
                };
                result.insert(current.to_string(), converted);
            }
            Value::Object(result)
        }
        _ => value.clone(),
    }
}

fn without_empty_reply_ids(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    let empty_reply = record
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .is_some_and(str::is_empty);
    if empty_reply {
        record.insert("replyToMessageId".to_string(), Value::Null);
    }
    let exchange_empty = record
        .get("exchange")
        .and_then(Value::as_object)
        .and_then(|exchange| exchange.get("replyToMessageId"))
        .and_then(Value::as_str)
        .is_some_and(str::is_empty);
    if exchange_empty
        && let Some(Value::Object(mut exchange)) = record.get("exchange").cloned()
    {
        exchange.insert("replyToMessageId".to_string(), Value::Null);
        record.insert("exchange".to_string(), Value::Object(exchange));
    }
    Value::Object(record)
}

fn routine_name_in_limit(name: &str, limit: usize) -> String {
    if utf16_len(name) <= limit {
        return name.to_string();
    }
    let mut units = 0;
    for (offset, character) in name.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return name[..offset].to_string();
        }
    }
    name.to_string()
}

fn with_routine_name_in_limit(value: Value, limit: usize) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    let Some(Value::Object(mut routine)) = record.get("routine").cloned() else {
        return Value::Object(record);
    };
    let Some(Value::String(name)) = routine.get("name").cloned() else {
        return Value::Object(record);
    };
    routine.insert(
        "name".to_string(),
        Value::String(routine_name_in_limit(&name, limit)),
    );
    record.insert("routine".to_string(), Value::Object(routine));
    Value::Object(record)
}

fn without_invalid_trace(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    if record.get("trace").is_some_and(|trace| !is_turn_trace(Json::of(&trace.to_string()))) {
        record.shift_remove("trace");
    }
    Value::Object(record)
}

fn invalid() -> Failure {
    Failure::message("Invalid conversation message.")
}

fn from_legacy(json: &str) -> Outcome<String> {
    let current = to_current_keys(&stored_json(json).map_err(|_| unavailable())?);
    let named = with_routine_name_in_limit(without_empty_reply_ids(current), ROUTINE_NAME_LIMIT);
    Ok(without_invalid_trace(named).to_string())
}

fn decode_with<T>(
    json: String,
    is_valid: impl Fn(&Record<'_>) -> Outcome<bool>,
    facts: impl Fn(&Record<'_>) -> Outcome<T>,
) -> Outcome<(String, T)> {
    if let Some(record) = Record::parse(&json)
        && record.get("senderBotId").is_none()
        && is_valid(&record)?
    {
        let facts = facts(&record)?;
        return Ok((json, facts));
    }
    let current = from_legacy(&json)?;
    let record = Record::parse(&current).ok_or_else(invalid)?;
    if !is_valid(&record)? {
        return Err(invalid());
    }
    let facts = facts(&record)?;
    Ok((current, facts))
}

pub fn decode<T>(
    db: &Connection,
    json: String,
    facts: impl Fn(&Record<'_>) -> Outcome<T>,
) -> Outcome<(String, T)> {
    decode_with(json, |message| Ok(is_message(message) && has_valid_blocks(db, message)?), facts)
}

pub fn decode_message(db: &Connection, json: String) -> Outcome<String> {
    decode(db, json, |_| Ok(())).map(|(message, ())| message)
}

pub fn decode_page_message<T>(
    db: &Connection,
    json: String,
    facts: impl Fn(&Record<'_>) -> Outcome<T>,
) -> Outcome<(String, T)> {
    let whole = if json.contains("\\u") { without_lone_surrogates(&json) } else { json };
    let (message, facts) = decode(db, whole, facts)?;
    if Json::of(&message).depth() > PAGE_DEPTH { Err(unavailable()) } else { Ok((message, facts)) }
}

pub fn decode_found_message(json: String) -> Outcome<String> {
    serde_json::from_str::<Value>(&json).map_err(|_| unavailable())?;
    let found = decode_with(json, |message| Ok(is_message(message)), |_| Ok(()));
    found.map(|(message, ())| message).map_err(|_| unavailable())
}
