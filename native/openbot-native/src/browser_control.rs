use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
        .get_or_init(|| serde_json::from_str(include_str!("../../openbot-browser-control/actions.json")).ok())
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
pub unsafe extern "C" fn openbot_native_browser_control_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn maps_browser_control_actions_with_utf8() {
        let act = run(json!({
            "op": "controlAction",
            "tool": "navigate",
            "direction": null,
            "actType": null
        }))
        .expect("controlAction");
        assert!(act.get("action").is_some());

        let sess = run(json!({
            "op": "sessionId",
            "threadId": "th-café",
            "turnId": "t1"
        }))
        .expect("sessionId");
        assert_eq!(sess["id"], "th-café:t1");
    }
}
