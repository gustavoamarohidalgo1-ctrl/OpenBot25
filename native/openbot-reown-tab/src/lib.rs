use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn reown_decision(
    owner_agent_id: Option<&str>,
    owner_thread_id: Option<&str>,
    owner_found: bool,
    owner_id: Option<&str>,
    owner_thread: Option<&str>,
) -> Value {
    let mut unchanged = true;
    let mut new_thread: Option<String> = owner_thread_id.map(|text| text.to_string());
    let mut new_agent: Option<String> = owner_agent_id.map(|text| text.to_string());
    if (owner_agent_id.is_some() || owner_thread_id.is_some()) && owner_found {
        new_thread = match (owner_thread_id, owner_thread) {
            (None, _) => None,
            (Some(current), _) => Some(match owner_thread {
                None => current.to_string(),
                Some(replacement) => replacement.to_string(),
            }),
        };
        new_agent = match owner_agent_id {
            None => None,
            Some(_) => owner_id.map(|text| text.to_string()),
        };
        unchanged = new_thread.as_deref() == owner_thread_id && new_agent.as_deref() == owner_agent_id;
    }
    let mut out = Map::new();
    out.insert("unchanged".to_string(), Value::Bool(unchanged));
    out.insert(
        "ownerThreadId".to_string(),
        match new_thread {
            Some(text) => Value::String(text),
            None => Value::Null,
        },
    );
    out.insert(
        "ownerAgentId".to_string(),
        match new_agent {
            Some(text) => Value::String(text),
            None => Value::Null,
        },
    );
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "reownDecision" => {
            let owner_agent_id = request.get("ownerAgentId").and_then(Value::as_str);
            let owner_thread_id = request.get("ownerThreadId").and_then(Value::as_str);
            let owner_found = request.get("ownerFound").and_then(Value::as_bool).unwrap_or(false);
            let owner_id = request.get("ownerId").and_then(Value::as_str);
            let owner_thread = request.get("ownerThread").and_then(Value::as_str);
            value_result(reown_decision(
                owner_agent_id,
                owner_thread_id,
                owner_found,
                owner_id,
                owner_thread,
            ))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_reown_tab_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_reown_tab_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
