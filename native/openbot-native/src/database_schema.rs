use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn db_versions(record: &Map<String, Value>) -> Vec<i64> {
    match record.get("versions") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_i64).collect(),
        _ => Vec::new(),
    }
}

fn validate_migration_registry(record: &Map<String, Value>) -> Value {
    let baseline = record.get("baseline").and_then(Value::as_i64).unwrap_or(8);
    let versions = db_versions(record);
    for (expected, version) in (baseline..).zip(versions) {
        if version != expected {
            return Value::String(format!(
                "OpenBot database migrations must be contiguous from version {baseline}; expected {expected}."
            ));
        }
    }
    Value::String(String::new())
}

fn validate_applied_versions(record: &Map<String, Value>) -> Value {
    let baseline = record.get("baseline").and_then(Value::as_i64).unwrap_or(8);
    let latest = record.get("latest").and_then(Value::as_i64).unwrap_or(baseline);
    let versions = db_versions(record);
    let newest = versions.last().copied().unwrap_or(0);
    if newest > latest {
        return Value::String(format!("newer:{newest}"));
    }
    let applied: Vec<i64> = versions.into_iter().filter(|version| *version >= baseline).collect();
    if applied.is_empty() {
        return Value::String(String::new());
    }
    let mut version = baseline;
    while version <= newest {
        if !applied.contains(&version) {
            return Value::String(format!("missing:{version}"));
        }
        version += 1;
    }
    Value::String(String::new())
}

fn latest_applied_version(record: &Map<String, Value>) -> Value {
    let baseline = record.get("baseline").and_then(Value::as_i64).unwrap_or(8);
    let versions = db_versions(record);
    let latest = versions
        .into_iter()
        .rfind(|version| *version >= baseline)
        .unwrap_or(baseline - 1);
    Value::String(latest.to_string())
}

fn assert_foreign_keys(record: &Map<String, Value>) -> Value {
    let read_pairs = |key: &str| -> Vec<(String, i64)> {
        match record.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_i64().unwrap_or(0)))
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let violations = read_pairs("violations");
    let before = read_pairs("before");
    let added: Vec<(String, i64)> = violations
        .iter()
        .filter_map(|(reference, count)| {
            let prior = before
                .iter()
                .find(|(known, _)| known == reference)
                .map_or(0, |(_, prior_count)| *prior_count);
            let delta = count - prior;
            (delta > 0).then(|| (reference.clone(), delta))
        })
        .collect();
    if added.is_empty() {
        let pairs: Vec<Value> = violations
            .into_iter()
            .map(|(reference, count)| Value::Array(vec![Value::String(reference), Value::from(count)]))
            .collect();
        return Value::String(Value::Array(pairs).to_string());
    }
    let total: i64 = added.iter().map(|(_, count)| *count).sum();
    let references: Vec<String> = added.into_iter().map(|(reference, _)| reference).collect();
    Value::String(format!(
        "OpenBot database migration produced {total} foreign-key violation(s) in {}.",
        references.join(", ")
    ))
}

fn read_applied_versions(record: &Map<String, Value>) -> Value {
    if record.get("hasTable") != Some(&Value::Bool(true)) {
        return Value::Array(Vec::new());
    }
    let versions = record
        .get("versions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut numbers = Vec::with_capacity(versions.len());
    for entry in versions {
        match entry.as_f64() {
            Some(value) if value.fract() == 0.0 && value.is_finite() => {
                numbers.push(Value::from(value as i64));
            }
            _ => {
                return Value::String(
                    "error:OpenBot database contains an invalid schema migration version.".to_string(),
                );
            }
        }
    }
    Value::Array(numbers)
}

fn db_js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    db_js_string(Some(item))
                }
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn read_fk_violations(record: &Map<String, Value>) -> Value {
    let rows = record
        .get("rows")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut counts: Vec<(String, i64)> = Vec::new();
    for row in rows {
        let reference = match row.as_object() {
            Some(entry) => format!(
                "{} -> {}",
                db_js_string(entry.get("table")),
                db_js_string(entry.get("parent"))
            ),
            None => "unknown".to_string(),
        };
        if let Some((_, count)) = counts.iter_mut().find(|(known, _)| *known == reference) {
            *count += 1;
        } else {
            counts.push((reference, 1));
        }
    }
    let rendered: Vec<Value> = counts
        .into_iter()
        .map(|(reference, count)| Value::Array(vec![Value::String(reference), Value::from(count)]))
        .collect();
    Value::Array(rendered)
}

fn assert_quick_check(record: &Map<String, Value>) -> Value {
    let problems = record
        .get("problems")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if problems.len() == 1 && problems.first().and_then(Value::as_str) == Some("ok") {
        Value::String("ok".to_string())
    } else {
        let text = record.get("errorText").and_then(Value::as_str).unwrap_or("");
        Value::String(format!("error:{text}"))
    }
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let value = match op {
        "readForeignKeyViolations" => read_fk_violations(record),
        "assertQuickCheck" => assert_quick_check(record),
        "readAppliedVersions" => read_applied_versions(record),
        "validateMigrationRegistry" => validate_migration_registry(record),
        "validateAppliedVersions" => validate_applied_versions(record),
        "latestAppliedVersion" => latest_applied_version(record),
        "assertForeignKeys" => assert_foreign_keys(record),
        _ => return None,
    };
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_schema_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_migrations_foreign_keys_and_quick_check() {
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "validateMigrationRegistry",
                "versions": [8, 9, 10],
                "baseline": 8
            }))
            .unwrap()["value"],
            ""
        );
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "validateAppliedVersions",
                "versions": [8, 10],
                "baseline": 8,
                "latest": 10
            }))
            .unwrap()["value"],
            "missing:9"
        );
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "latestAppliedVersion",
                "versions": [8, 9],
                "baseline": 8
            }))
            .unwrap()["value"],
            "9"
        );
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "assertQuickCheck",
                "problems": ["ok"],
                "errorText": "bad"
            }))
            .unwrap()["value"],
            "ok"
        );
        let fk = dispatch(&serde_json::json!({
            "op": "readForeignKeyViolations",
            "rows": [{ "table": "t", "parent": "p" }, { "table": "t", "parent": "p" }]
        }))
        .unwrap();
        assert_eq!(fk["value"], serde_json::json!([["t -> p", 2]]));
    }
}
