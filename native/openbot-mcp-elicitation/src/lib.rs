use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn empty_content() -> Value {
    Value::Object(Map::new())
}

fn outcome(action: &str, content: Value, meta: Value) -> Value {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("content".to_string(), content);
    out.insert("_meta".to_string(), meta);
    Value::Object(out)
}

fn fields_outcome() -> Value {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String("fields".to_string()));
    out.insert("content".to_string(), Value::Null);
    out.insert("_meta".to_string(), Value::Null);
    Value::Object(out)
}

struct ElicitationInput<'a> {
    mode: Option<&'a str>,
    has_properties: bool,
    selected: Option<&'a str>,
    sign_in_done: &'a str,
    sign_in_decline: &'a str,
    persist_always: bool,
    allow_once: &'a str,
    allow_always: &'a str,
    decline: &'a str,
}

fn decision_outcome(input: &ElicitationInput) -> Value {
    let mode = input.mode;
    let has_properties = input.has_properties;
    let selected = input.selected;
    let sign_in_done = input.sign_in_done;
    let sign_in_decline = input.sign_in_decline;
    let persist_always = input.persist_always;
    let allow_once = input.allow_once;
    let allow_always = input.allow_always;
    let decline = input.decline;
    if mode == Some("url") {
        if selected == Some(sign_in_done) {
            return outcome("accept", Value::Null, Value::Null);
        }
        if selected == Some(sign_in_decline) {
            return outcome("decline", Value::Null, Value::Null);
        }
        return outcome("cancel", Value::Null, Value::Null);
    }
    if has_properties {
        return fields_outcome();
    }
    if selected == Some(allow_once) {
        return outcome("accept", empty_content(), Value::Null);
    }
    if selected == Some(allow_always) && persist_always {
        let mut meta = Map::new();
        meta.insert("persist".to_string(), Value::String("always".to_string()));
        return outcome("accept", empty_content(), Value::Object(meta));
    }
    if selected == Some(decline) {
        return outcome("decline", Value::Null, Value::Null);
    }
    outcome("cancel", Value::Null, Value::Null)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "mcpElicitationDecisionOp" => {
            let field = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("");
            let mode = request.get("mode").and_then(Value::as_str);
            let has_properties = request.get("hasProperties").and_then(Value::as_bool).unwrap_or(false);
            let selected = request.get("selected").and_then(Value::as_str);
            let persist_always = request.get("persistAlways").and_then(Value::as_bool).unwrap_or(false);
            let input = ElicitationInput {
                mode,
                has_properties,
                selected,
                sign_in_done: field("signInDone"),
                sign_in_decline: field("signInDecline"),
                persist_always,
                allow_once: field("allowOnce"),
                allow_always: field("allowAlways"),
                decline: field("decline"),
            };
            value_result(decision_outcome(&input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_elicitation_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_elicitation_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
