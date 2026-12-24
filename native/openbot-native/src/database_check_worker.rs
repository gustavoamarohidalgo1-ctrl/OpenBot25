use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(integer) => integer.to_string(),
            None => number.as_f64().map(|text| text.to_string()).unwrap_or_default(),
        },
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn decision(problems: Value, failure: String, code: i64, outcome: &str) -> Value {
    let mut out = Map::new();
    out.insert("outcome".to_string(), Value::String(outcome.to_string()));
    out.insert("problems".to_string(), problems);
    out.insert("failure".to_string(), Value::String(failure));
    out.insert("code".to_string(), Value::from(code));
    Value::Object(out)
}

fn check_decision(message: &Value, database_path: &str, base_name: &str) -> Value {
    let Value::Object(map) = message else {
        return decision(Value::Array(Vec::new()), String::new(), 0, "invalid");
    };
    if let Some(Value::Array(problems)) = map.get("problems") {
        return decision(Value::Array(problems.clone()), String::new(), 0, "problems");
    }
    let failure = js_string(map.get("failure")).replace(database_path, base_name);
    let code = map
        .get("code")
        .and_then(Value::as_f64)
        .map(|text| text as i64)
        .unwrap_or(0);
    if matches!(code & 0xff, 11 | 26) {
        decision(Value::Array(Vec::new()), failure, code, "damaged")
    } else {
        decision(Value::Array(Vec::new()), failure, code, "other")
    }
}

fn prune_statements() -> Value {
    let fragment = "\n    aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ?\n      AND (json_type(payload_json, '$.snapshot') = 'object'\n        OR json_type(payload_json, '$.streamedMessage') = 'object')";
    let mut out = Map::new();
    out.insert("supersededFragment".to_string(), Value::String(fragment.to_string()));
    out.insert(
        "deleteActivitiesSql".to_string(),
        Value::String(format!(
            "DELETE FROM projection_thread_activities\n     WHERE thread_id = ? AND last_event_sequence IN (\n       SELECT sequence FROM orchestration_events WHERE {fragment}\n     )"
        )),
    );
    out.insert(
        "deleteEventsSql".to_string(),
        Value::String(format!(
            "DELETE FROM orchestration_events WHERE {fragment} RETURNING command_id"
        )),
    );
    Value::Object(out)
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "checkResultDecision" => {
            let message = record.get("message")?;
            let database_path = record.get("databasePath")?.as_str()?;
            let base_name = record.get("baseName")?.as_str()?;
            result.insert(
                "value".to_string(),
                check_decision(message, database_path, base_name),
            );
        }
        "redactDatabasePath" => {
            let failure = record.get("failure")?.as_str()?;
            let database_path = record.get("databasePath")?.as_str()?;
            let base_name = record.get("baseName")?.as_str()?;
            result.insert(
                "value".to_string(),
                Value::String(failure.replace(database_path, base_name)),
            );
        }
        "codeOrZero" => {
            let message = record.get("message")?;
            let code = message
                .as_object()
                .and_then(|map| map.get("code"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            result.insert("value".to_string(), Value::from(code));
        }
        "isDamagedCode" => {
            let code = record.get("code")?.as_f64()?;
            let masked = code as i64 & 0xff;
            result.insert("value".to_string(), Value::Bool(matches!(masked, 11 | 26)));
        }
        "isProblemsMessage" => {
            let message = record.get("message")?;
            let found = message
                .as_object()
                .and_then(|map| map.get("problems"))
                .is_some_and(Value::is_array);
            result.insert("value".to_string(), Value::Bool(found));
        }
        "conversationPruneAll" => {
            result.insert("value".to_string(), prune_statements());
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_check_worker_v1(input: *const c_char) -> *mut c_char {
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
    fn classifies_check_results_and_builds_prune_sql() {
        let damaged = dispatch(&serde_json::json!({
            "op": "checkResultDecision",
            "message": { "failure": "bad /tmp/ñ/openbot.db", "code": 267 },
            "databasePath": "/tmp/ñ/openbot.db",
            "baseName": "openbot.db"
        }))
        .unwrap();
        assert_eq!(damaged["value"]["outcome"], "damaged");
        assert_eq!(damaged["value"]["failure"], "bad openbot.db");

        let prune = dispatch(&serde_json::json!({ "op": "conversationPruneAll" })).unwrap();
        assert!(prune["value"]["deleteEventsSql"]
            .as_str()
            .unwrap()
            .contains("RETURNING command_id"));
    }
}
