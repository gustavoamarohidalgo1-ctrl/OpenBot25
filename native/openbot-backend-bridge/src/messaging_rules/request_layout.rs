use crate::js_text::{optional_text, record_field, text_field};
use serde_json::{Map, Value, json};

type Fields = Map<String, Value>;

fn names<'a>(record: &'a Fields, key: &str) -> Vec<&'a str> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn field_kind(route: &Fields, row_fields: &Fields, name: &str) -> Value {
    let row = route
        .get("rows")
        .and_then(|rows| rows.get(name))
        .and_then(Value::as_str)
        .filter(|row| !row.is_empty());
    if let Some(row) = row {
        return row_fields.get(row).cloned().unwrap_or_else(|| json!([]));
    }
    let kind = if names(route, "constants").contains(&name) {
        "constant"
    } else if names(route, "copy").contains(&name) {
        "copy"
    } else if names(route, "nulls").contains(&name) {
        "nullable"
    } else {
        "input"
    };
    Value::from(kind)
}

pub fn request_layout(input: &Fields) -> Result<Value, String> {
    let name = text_field(input, "name")?;
    let route = record_field(input, "route")?;
    let request_fields = record_field(input, "requestFields")?;
    let row_fields = record_field(input, "rowFields")?;
    let base = optional_text(route, "base")?
        .map(|base| names(request_fields, base))
        .unwrap_or_default();
    let mut fields = Map::new();
    for field in base
        .into_iter()
        .chain(names(route, "fields"))
        .chain(names(route, "constants"))
    {
        fields.insert(field.to_string(), field_kind(route, row_fields, field));
    }
    let method = optional_text(route, "method")?
        .unwrap_or_else(|| name.rsplit_once('.').map_or(name, |(_, last)| last));
    Ok(json!({
        "api": optional_text(route, "api")?.unwrap_or(""),
        "method": method,
        "phase": optional_text(route, "phase")?.unwrap_or(""),
        "fields": fields,
        "input": optional_text(route, "input")?,
    }))
}
