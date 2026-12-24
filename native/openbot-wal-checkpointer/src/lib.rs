use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn number_field(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn checkpoint_result(message: &Value) -> Value {
    let mut result = Map::new();
    match message {
        Value::Object(map) => {
            let failure = map.get("failure").cloned().unwrap_or(Value::Null);
            result.insert("failure".to_string(), failure);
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

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "checkpointResult" => {
            let message = request.get("message").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), checkpoint_result(message));
            Ok(Value::Object(result))
        }
        "adaptCommitsPerCheckpoint" => {
            let frames = number_field(&request, "frames");
            let since = number_field(&request, "commitsSinceCheckpoint");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(adapt_commits(frames, since)));
            Ok(Value::Object(result))
        }
        "checkpointPages" => {
            let backstop = request.get("backstop").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(checkpoint_pages(backstop)));
            Ok(Value::Object(result))
        }
        "checkpointGapMs" => {
            let per = number_field(&request, "perCheckpoint");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(checkpoint_gap_ms(per)));
            Ok(Value::Object(result))
        }
        "framesPerCommit" => {
            let frames = number_field(&request, "frames");
            let since = number_field(&request, "commitsSinceCheckpoint");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(frames / since.max(1.0)));
            Ok(Value::Object(result))
        }
        "lastRequestGap" => {
            let now = number_field(&request, "nowMs");
            let last = number_field(&request, "lastRequestAt");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(now - last));
            Ok(Value::Object(result))
        }
        "clampCommits" => {
            let commits = number_field(&request, "commits");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(commits.clamp(1.0, 64.0)));
            Ok(Value::Object(result))
        }
        "adaptFloor" => {
            let per_commit = number_field(&request, "perCommit");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from((2000.0 / per_commit).floor()));
            Ok(Value::Object(result))
        }
        "stoppedOrRequested" => {
            let stopped = request.get("stopped").and_then(Value::as_bool).unwrap_or(false);
            let requested = request.get("requested").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(stopped || requested));
            Ok(Value::Object(result))
        }
        "isRunningState" => {
            let state = request
                .get("state")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_running_state(state)));
            Ok(Value::Object(result))
        }
        "commitsBelow" => {
            let commits = number_field(&request, "commits");
            let per_checkpoint = number_field(&request, "perCheckpoint");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(commits < per_checkpoint));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_wal_checkpointer_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_wal_checkpointer_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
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

fn checkpoint_gap_ms(per_checkpoint: f64) -> f64 {
    (1000.0 * per_checkpoint) / 64.0
}

fn is_running_state(state: i64) -> bool {
    state == 1
}

fn checkpoint_pages(backstop: bool) -> i64 {
    if backstop {
        8000
    } else {
        2000
    }
}
