use super::{bounded_limit, invalid, staging};
use serde_json::{Map, Number, Value};

fn column<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    let raw = match key {
        "sessionId" => "session_id",
        "turnId" => "turn_id",
        "status" => "turn_status",
        "startedAt" => "turn_started_at",
        "updatedAt" => "updated_at",
        "itemKey" => "item_key",
        "itemIndex" => "item_index",
        "itemJson" => "item_json",
        _ => key,
    };
    record.get(raw).or_else(|| record.get(key))
}

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match column(record, key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn req_number(record: &Map<String, Value>, key: &str) -> Result<Number, String> {
    match column(record, key) {
        Some(Value::Number(number)) => Ok(number.clone()),
        _ => Err(invalid()),
    }
}

fn opt_string(record: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match column(record, key) {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Err(invalid()),
    }
}

fn opt_number(record: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match column(record, key) {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::Number(number)) => Ok(Value::Number(number.clone())),
        _ => Err(invalid()),
    }
}

pub fn turns(rows: &[Value], limit: Option<f64>) -> Result<Value, String> {
    let bounded = bounded_limit(limit);
    let mut turns = Vec::new();
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let mut entry = Map::new();
        entry.insert(
            "sessionId".to_string(),
            Value::String(req_string(record, "sessionId")?),
        );
        entry.insert(
            "turnId".to_string(),
            Value::String(req_string(record, "turnId")?),
        );
        entry.insert("status".to_string(), opt_string(record, "status")?);
        entry.insert("startedAt".to_string(), opt_number(record, "startedAt")?);
        entry.insert(
            "complete".to_string(),
            Value::Bool(req_number(record, "complete")?.as_i64() == Some(1)),
        );
        entry.insert(
            "imported".to_string(),
            Value::Bool(req_number(record, "imported")?.as_i64() == Some(1)),
        );
        entry.insert(
            "updatedAt".to_string(),
            Value::String(req_string(record, "updatedAt")?),
        );
        turns.push(Value::Object(entry));
    }
    let next_cursor = match (bounded == turns.len() as f64, turns.last()) {
        (true, Some(last)) => {
            let last_record = last.as_object().ok_or_else(invalid)?;
            let mut cursor = Map::new();
            cursor.insert(
                "startedAt".to_string(),
                last_record.get("startedAt").cloned().unwrap_or(Value::Null),
            );
            cursor.insert(
                "turnId".to_string(),
                last_record.get("turnId").cloned().unwrap_or(Value::Null),
            );
            Value::Object(cursor)
        }
        _ => Value::Null,
    };
    let mut result = Map::new();
    result.insert("turns".to_string(), Value::Array(turns));
    result.insert("nextCursor".to_string(), next_cursor);
    Ok(Value::Object(result))
}
pub fn items(rows: &[Value]) -> Result<Value, String> {
    let mut items = Vec::new();
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let item_json = req_string(record, "itemJson")?;
        if staging::is_compacted(&item_json) {
            return Err(invalid());
        }
        let mut entry = Map::new();
        entry.insert(
            "sessionId".to_string(),
            Value::String(req_string(record, "sessionId")?),
        );
        entry.insert(
            "turnId".to_string(),
            Value::String(req_string(record, "turnId")?),
        );
        entry.insert(
            "itemKey".to_string(),
            Value::String(req_string(record, "itemKey")?),
        );
        entry.insert(
            "itemIndex".to_string(),
            Value::Number(req_number(record, "itemIndex")?),
        );
        let item = staging::decode_item(&item_json)?;
        entry.insert("item".to_string(), Value::Object(item));
        entry.insert(
            "imported".to_string(),
            Value::Bool(req_number(record, "imported")?.as_i64() == Some(1)),
        );
        entry.insert(
            "updatedAt".to_string(),
            Value::String(req_string(record, "updatedAt")?),
        );
        items.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("items".to_string(), Value::Array(items));
    Ok(Value::Object(result))
}
