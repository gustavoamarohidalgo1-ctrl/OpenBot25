use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn number_field(record: &Map<String, Value>, key: &str) -> f64 {
    record.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn checkpoint_result(message: &Value) -> Value {
    let mut result = Map::new();
    match message {
        Value::Object(map) => {
            result.insert("failure".to_string(), map.get("failure").cloned().unwrap_or(Value::Null));
            result.insert(
                "frames".to_string(),
                Value::from(map.get("frames").and_then(Value::as_f64).unwrap_or(0.0)),
            );
        }
        Value::Array(_) => {
            result.insert("failure".to_string(), Value::Null);
            result.insert("frames".to_string(), Value::from(0.0));
        }
        _ => {
            result.insert(
                "failure".to_string(),
                Value::String("Invalid checkpoint result".to_string()),
            );
            result.insert("frames".to_string(), Value::from(0.0));
        }
    }
    Value::Object(result)
}

fn adapt_commits(frames: f64, commits_since: f64) -> f64 {
    if !frames.is_finite() || !commits_since.is_finite() {
        return 64.0;
    }
    let frames_per_commit = frames / commits_since.max(1.0);
    let commits = if frames_per_commit > 0.0 {
        (2000.0 / frames_per_commit).floor()
    } else {
        64.0
    };
    commits.clamp(1.0, 64.0)
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "checkpointResult" => {
            result.insert("value".to_string(), checkpoint_result(record.get("message")?));
        }
        "adaptCommitsPerCheckpoint" => {
            let frames = number_field(record, "frames");
            let since = number_field(record, "commitsSinceCheckpoint");
            result.insert("value".to_string(), Value::from(adapt_commits(frames, since)));
        }
        "checkpointPages" => {
            let backstop = record.get("backstop").and_then(Value::as_bool).unwrap_or(false);
            result.insert("value".to_string(), Value::from(if backstop { 8000 } else { 2000 }));
        }
        "isRunningState" => {
            let state = record.get("state")?.as_i64()?;
            result.insert("value".to_string(), Value::Bool(state == 1));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_thread_ops_v1(input: *const c_char) -> *mut c_char {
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
    fn adapts_commits_per_checkpoint() {
        let adapt = dispatch(&serde_json::json!({
            "op": "adaptCommitsPerCheckpoint",
            "frames": 1000.0,
            "commitsSinceCheckpoint": 2.0
        }))
        .unwrap();
        assert_eq!(adapt["value"], 4.0);
    }
}
