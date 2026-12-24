use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn is_active_status(status: &str) -> bool {
    matches!(status, "queued" | "starting" | "running")
}

fn kind_result(kind: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Value::Object(result)
}

fn message_deletion_guard(request: &Value) -> Result<Value, String> {
    let delete_any = required_bool(request, "deleteAny")?;
    let member_id = optional_string(request, "memberId")?;
    let author = required_string(request, "author")?;
    let source = optional_string(request, "source")?;
    let sender_member_id = optional_string(request, "senderMemberId")?;
    let status = required_string(request, "status")?;
    let turn_id = optional_string(request, "turnId")?;
    let active_turn_id = optional_string(request, "activeTurnId")?;
    let delivery_status = optional_string(request, "deliveryStatus")?;
    let mailbox_delivery_status = optional_string(request, "mailboxDeliveryStatus")?;
    let sent_by = author == "user" && source.as_deref() != Option::Some("routine") && sender_member_id == member_id;
    if !delete_any && !sent_by {
        return Ok(kind_result("forbidden"));
    }
    let busy = status == "streaming"
        || (active_turn_id.is_some() && turn_id == active_turn_id)
        || delivery_status.as_deref().is_some_and(is_active_status)
        || mailbox_delivery_status.as_deref().is_some_and(is_active_status);
    Ok(kind_result(if busy { "busy" } else { "ok" }))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "messageDeletionGuard" => message_deletion_guard(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_message_deletion_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_message_deletion_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
