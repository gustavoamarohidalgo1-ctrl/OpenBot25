use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn superseded_fragment() -> String {
    "\n    aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ?\n      AND (json_type(payload_json, '$.snapshot') = 'object'\n        OR json_type(payload_json, '$.streamedMessage') = 'object')"
        .to_string()
}

fn prune_statements() -> Value {
    let fragment = superseded_fragment();
    let mut out = Map::new();
    set_field(&mut out, "supersededFragment", Value::String(fragment.clone()));
    set_field(
        &mut out,
        "deleteActivitiesSql",
        Value::String(format!(
            "DELETE FROM projection_thread_activities\n     WHERE thread_id = ? AND last_event_sequence IN (\n       SELECT sequence FROM orchestration_events WHERE {fragment}\n     )"
        )),
    );
    set_field(
        &mut out,
        "deleteEventsSql",
        Value::String(format!(
            "DELETE FROM orchestration_events WHERE {fragment} RETURNING command_id"
        )),
    );
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "conversationPruneAll" => value_result(prune_statements()),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_prune_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_prune_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
