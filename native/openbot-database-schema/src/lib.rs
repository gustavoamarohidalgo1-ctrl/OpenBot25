use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn db_versions(request: &Value) -> Vec<i64> {
    match request.get("versions") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_i64).collect(),
        _ => Vec::new(),
    }
}

fn db_op_validate_migration_registry(request: &Value) -> Result<Value, String> {
    let baseline = request.get("baseline").and_then(Value::as_i64).unwrap_or(8);
    let versions = db_versions(request);
    let mut expected = baseline;
    for version in &versions {
        if *version != expected {
            return string_result(format!(
                "OpenBot database migrations must be contiguous from version {}; expected {}.",
                baseline, expected
            ));
        }
        expected += 1;
    }
    string_result(String::new())
}

fn db_op_validate_applied_versions(request: &Value) -> Result<Value, String> {
    let baseline = request.get("baseline").and_then(Value::as_i64).unwrap_or(8);
    let latest = request.get("latest").and_then(Value::as_i64).unwrap_or(baseline);
    let versions = db_versions(request);
    let newest = versions.last().copied().unwrap_or(0);
    if newest > latest {
        return string_result(format!("newer:{}", newest));
    }
    let applied: Vec<i64> = versions.iter().copied().filter(|version| *version >= baseline).collect();
    if applied.is_empty() {
        return string_result(String::new());
    }
    let mut version = baseline;
    while version <= newest {
        if !applied.contains(&version) {
            return string_result(format!("missing:{}", version));
        }
        version += 1;
    }
    string_result(String::new())
}

fn db_op_latest_applied_version(request: &Value) -> Result<Value, String> {
    let baseline = request.get("baseline").and_then(Value::as_i64).unwrap_or(8);
    let versions = db_versions(request);
    let latest = versions
        .iter()
        .copied()
        .filter(|version| *version >= baseline)
        .last()
        .unwrap_or(baseline - 1);
    string_result(latest.to_string())
}

fn db_op_assert_foreign_keys(request: &Value) -> Result<Value, String> {
    let read_pairs = |key: &str| -> Vec<(String, i64)> {
        match request.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    Some((
                        pair.first()?.as_str()?.to_string(),
                        pair.get(1)?.as_i64().unwrap_or(0),
                    ))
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
            if delta > 0 {
                Some((reference.clone(), delta))
            } else {
                None
            }
        })
        .collect();
    if added.is_empty() {
        let pairs: Vec<Value> = violations
            .iter()
            .map(|(reference, count)| {
                Value::Array(vec![Value::String(reference.clone()), Value::from(*count)])
            })
            .collect();
        return string_result(Value::Array(pairs).to_string());
    }
    let total: i64 = added.iter().map(|(_, count)| *count).sum();
    let references: Vec<String> = added.iter().map(|(reference, _)| reference.clone()).collect();
    string_result(format!(
        "OpenBot database migration produced {} foreign-key violation(s) in {}.",
        total,
        references.join(", ")
    ))
}

fn db_op_read_applied_versions(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("hasTable") != Some(&Value::Bool(true)) {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(result));
    }
    let versions = record.get("versions").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut numbers: Vec<Value> = Vec::new();
    for entry in &versions {
        match entry.as_f64() {
            Some(value) if value.fract() == 0.0 && value.is_finite() => {
                numbers.push(Value::from(value as i64));
            }
            _ => {
                let mut result = Map::new();
                result.insert(
                    "value".to_string(),
                    Value::String(
                        "error:OpenBot database contains an invalid schema migration version.".to_string(),
                    ),
                );
                return Ok(Value::Object(result));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(numbers));
    Ok(Value::Object(result))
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

fn db_op_read_fk_violations(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut counts: Vec<(String, i64)> = Vec::new();
    for row in &rows {
        let reference = match row.as_object() {
            Some(entry) => format!(
                "{} -> {}",
                db_js_string(entry.get("table")),
                db_js_string(entry.get("parent"))
            ),
            None => "unknown".to_string(),
        };
        match counts.iter_mut().find(|(known, _)| *known == reference) {
            Some((_, count)) => *count += 1,
            None => {
                order.push(reference.clone());
                counts.push((reference, 1));
            }
        }
    }
    let rendered: Vec<Value> = order
        .iter()
        .map(|reference| {
            let count = counts
                .iter()
                .find(|(known, _)| known == reference)
                .map(|(_, count)| *count)
                .unwrap_or(0);
            Value::Array(vec![Value::String(reference.clone()), Value::from(count)])
        })
        .collect();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(rendered));
    Ok(Value::Object(result))
}

fn db_op_assert_quick_check(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let problems = record.get("problems").and_then(Value::as_array).cloned().unwrap_or_default();
    let ok = problems.len() == 1 && problems.first().and_then(Value::as_str) == Some("ok");
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        if ok {
            Value::String("ok".to_string())
        } else {
            Value::String(format!(
                "error:{}",
                record.get("errorText").and_then(Value::as_str).unwrap_or("")
            ))
        },
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "readForeignKeyViolations" => db_op_read_fk_violations(&request),
        "assertQuickCheck" => db_op_assert_quick_check(&request),
        "readAppliedVersions" => db_op_read_applied_versions(&request),
        "validateMigrationRegistry" => db_op_validate_migration_registry(&request),
        "validateAppliedVersions" => db_op_validate_applied_versions(&request),
        "latestAppliedVersion" => db_op_latest_applied_version(&request),
        "assertForeignKeys" => db_op_assert_foreign_keys(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_database_schema_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_database_schema_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return 3;
    }
    let request_text = unsafe { CStr::from_ptr(request) }.to_string_lossy();
    let response: Result<String, String> = match serde_json::from_str::<Value>(request_text.trim_end_matches('\n')) {
        Ok(value) => match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        },
        Err(_) => Ok(serde_json::json!({ "ok": false, "code": invalid() }).to_string()),
    };
    let text = match response {
        Ok(text) => text,
        Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
    };
    let bytes = text.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
        out.add(bytes.len()).write(0);
    }
    0
}
