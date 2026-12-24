use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn archive_decision_op(request: &Value) -> Result<Value, String> {
    let failure_present = required_bool(request, "failurePresent")?;
    let in_use = required_bool(request, "inUse")?;
    let has_newest = required_bool(request, "hasNewest")?;
    let action = if !failure_present {
        "done"
    } else if !in_use || !has_newest {
        "log"
    } else {
        "schedule"
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn settles_op(request: &Value) -> Result<Value, String> {
    let has_newest = required_bool(request, "hasNewest")?;
    let newest_failed = required_bool(request, "newestFailed")?;
    let newest_missing = required_bool(request, "newestMissing")?;
    let newest_equals_turn = required_bool(request, "newestEqualsTurn")?;
    let archive_kind = match request.get("archiveKind") {
        Some(Value::String(text))
            if matches!(text.as_str(), "none" | "success" | "missing" | "inUse" | "other") =>
        {
            text.clone()
        }
        _ => return Err(invalid()),
    };
    let (settles, log_kept_replaced, log_failure) = if !has_newest {
        (false, false, false)
    } else if newest_failed {
        (newest_missing, false, false)
    } else if !newest_equals_turn {
        (true, true, false)
    } else {
        match archive_kind.as_str() {
            "success" | "missing" => (true, false, false),
            "inUse" => (false, false, false),
            "other" => (false, false, true),
            _ => (false, false, false),
        }
    };
    let mut result = Map::new();
    result.insert("settles".to_string(), Value::Bool(settles));
    result.insert(
        "logKeptReplaced".to_string(),
        Value::Bool(log_kept_replaced),
    );
    result.insert("logFailure".to_string(), Value::Bool(log_failure));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "archiveDecision" => archive_decision_op(&request),
        "settles" => settles_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_codex_archive_retries_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_codex_archive_retries_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
