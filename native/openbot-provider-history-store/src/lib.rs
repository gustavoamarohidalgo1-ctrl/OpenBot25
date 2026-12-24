use serde_json::{Map, Value};

pub mod page;
pub mod staging;

fn invalid() -> String {
    "invalidRequest".to_string()
}

pub fn bounded_limit(value: Option<f64>) -> f64 {
    match value {
        Some(value) if value.is_finite() => value.floor().clamp(1.0, 500.0),
        _ => 50.0,
    }
}

fn merge_stored_item(parsed: &Value, decoded: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let decoded_type = decoded.get("type").cloned().ok_or_else(invalid)?;
    out.insert("type".to_string(), decoded_type);
    if let Some(record) = parsed.as_object() {
        for (key, value) in record {
            out.insert(key.clone(), value.clone());
        }
    }
    for (key, value) in decoded {
        out.insert(key.clone(), value.clone());
    }
    Ok(out)
}

fn merged_item(previous: &Map<String, Value>, next: &Map<String, Value>) -> Map<String, Value> {
    let mut out = previous.clone();
    for (key, value) in next {
        out.insert(key.clone(), value.clone());
    }
    let previous_text = previous.get("text").and_then(Value::as_str);
    let next_text = next.get("text").and_then(Value::as_str);
    if let (Some(previous_text), Some(next_text)) = (previous_text, next_text) {
        let text = if next_text.starts_with(previous_text) {
            next_text.to_string()
        } else if previous_text.starts_with(next_text) || previous_text.ends_with(next_text) {
            previous_text.to_string()
        } else {
            format!("{previous_text}{next_text}")
        };
        out.insert("text".to_string(), Value::String(text));
    }
    out
}
