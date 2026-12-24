use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn xx_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}


fn crs_op_unread_state_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("firstRowFound") {
        "empty"
    } else if !flag("rowValid") {
        "malformed"
    } else {
        "ok"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "unreadCount".to_string(),
        record
            .get("unreadCount")
            .and_then(Value::as_f64)
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    out.insert(
        "firstUnreadMessageId".to_string(),
        record
            .get("firstMessageId")
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    xx_value_result(Value::Object(out))
}


fn crs_op_migration_cursor(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let cursor = record.get("cursor").and_then(Value::as_str);
    let mut out = Map::new();
    out.insert(
        "cursorFound".to_string(),
        Value::Bool(cursor.is_some()),
    );
    out.insert(
        "cursor".to_string(),
        cursor
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    xx_value_result(Value::Object(out))
}

fn crs_op_initialize_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let present = record.get("threadPresent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(present));
    xx_value_result(Value::Object(out))
}

fn crs_op_state_from_db_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("inTransaction") {
        "inTransaction"
    } else if flag("memoMatches") && flag("knownFound") {
        "knownHit"
    } else if !flag("memoMatches") {
        "memoReset"
    } else {
        "loadState"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    xx_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "stateFromDatabaseDecision" => crs_op_state_from_db_decision(&request),
        "initializeGuard" => crs_op_initialize_guard(&request),
        "migrationCursor" => crs_op_migration_cursor(&request),
        "unreadStateDecision" => crs_op_unread_state_decision(&request),

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_read_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_read_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
