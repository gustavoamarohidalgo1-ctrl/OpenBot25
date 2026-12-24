use rusqlite::types::ValueRef;
use rusqlite::{Connection, Error, params_from_iter};
use serde_json::{Map, Value};

pub fn error_parts(error: &Error) -> (String, Option<i32>) {
    match error {
        Error::SqlInputError {
            error: sqlite_error,
            msg,
            ..
        } => (msg.clone(), Some(sqlite_error.extended_code)),
        Error::SqliteFailure(code, message) => (
            message.clone().unwrap_or_else(|| error.to_string()),
            Some(code.extended_code),
        ),
        other => (other.to_string(), None),
    }
}

pub fn sql_value(value: &Value) -> rusqlite::types::Value {
    match value {
        Value::Null => rusqlite::types::Value::Null,
        Value::Bool(flag) => rusqlite::types::Value::Integer(i64::from(*flag)),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => rusqlite::types::Value::Integer(integer),
            None => rusqlite::types::Value::Real(number.as_f64().unwrap_or(0.0)),
        },
        Value::String(text) => rusqlite::types::Value::Text(text.clone()),
        other => rusqlite::types::Value::Text(other.to_string()),
    }
}

pub fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => Value::from(number),
        ValueRef::Real(number) => serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number),
        ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => {
            let mut object = Map::new();
            object.insert("blobBytes".to_string(), Value::from(bytes.len()));
            Value::Object(object)
        }
    }
}

pub fn query_json(connection: &Connection, sql: &str, parameters: &[Value]) -> Result<Vec<Value>, String> {
    let mut statement = connection.prepare(sql).map_err(|error| error_parts(&error).0)?;
    let columns: Vec<String> = statement.column_names().iter().map(|name| name.to_string()).collect();
    let values: Vec<rusqlite::types::Value> = parameters.iter().map(sql_value).collect();
    let mut rows = statement
        .query(params_from_iter(values.iter()))
        .map_err(|error| error_parts(&error).0)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|error| error_parts(&error).0)? {
        let mut object = Map::with_capacity(columns.len());
        for (index, name) in columns.iter().enumerate() {
            let value = row.get_ref(index).map_err(|error| error_parts(&error).0)?;
            object.insert(name.clone(), cell(value));
        }
        out.push(Value::Object(object));
    }
    Ok(out)
}

pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", control as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
