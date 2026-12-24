use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn session_id(request: &Value) -> Result<Value, String> {
    let thread_id = string_field(request, "threadId")?;
    let turn_id = string_field(request, "turnId")?;
    let mut result = Map::new();
    result.insert(
        "id".to_string(),
        Value::String(format!("{thread_id}:{turn_id}")),
    );
    Ok(Value::Object(result))
}

fn action_table() -> Result<&'static Value, String> {
    static TABLE: std::sync::OnceLock<Option<Value>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| serde_json::from_str(include_str!("../actions.json")).ok())
        .as_ref()
        .ok_or_else(invalid)
}

fn control_action(request: &Value) -> Result<Value, String> {
    let tool = string_field(request, "tool")?;
    let direction = nullable_string_field(request, "direction")?;
    let act_type = nullable_string_field(request, "actType")?;
    let action = match tool.as_str() {
        "navigate" => direction
            .as_deref()
            .filter(|direction| matches!(*direction, "back" | "forward" | "reload"))
            .unwrap_or("open"),
        "act" => act_type.as_deref().unwrap_or(""),
        _ => action_table()?["action"]
            .get(&tool)
            .and_then(Value::as_str)
            .unwrap_or("snapshot"),
    };
    Ok(serde_json::json!({"action": action}))
}

fn detail_action(request: &Value) -> Result<Value, String> {
    let tool = string_field(request, "tool")?;
    let detail = action_table()?["detail"].get(&tool).and_then(Value::as_str);
    Ok(serde_json::json!({"detailAction": detail}))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "sessionId" => session_id(&request),
        "controlAction" => control_action(&request),
        "detailAction" => detail_action(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_control_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_browser_control_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
