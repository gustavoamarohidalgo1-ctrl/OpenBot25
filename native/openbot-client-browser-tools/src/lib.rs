use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_text(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_number(parent: &Value, name: &str) -> Result<Value, String> {
    match parent.get(name) {
        Some(Value::Number(value)) => Ok(Value::Number(value.clone())),
        _ => Err(invalid()),
    }
}

fn tagged(kind: &str) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("result".to_string(), Value::String(kind.to_string()));
    out
}

fn client_target(request: &Value) -> Result<Value, String> {
    let target = request.get("target").and_then(Value::as_object).ok_or_else(invalid)?;
    let kind = required_text(&Value::Object(target.clone()), "kind")?;
    let record = Value::Object(target.clone());
    let out = match kind.as_str() {
        "ref" => {
            let mut mapped = tagged("ref");
            mapped.insert("ref".to_string(), Value::String(required_text(&record, "ref")?));
            mapped
        }
        "point" => {
            let mut mapped = tagged("point");
            mapped.insert("x".to_string(), required_number(&record, "x")?);
            mapped.insert("y".to_string(), required_number(&record, "y")?);
            mapped
        }
        "role" => {
            let mut mapped = tagged("error");
            mapped.insert(
                "message".to_string(),
                Value::String("On a Chrome tab, use a ref, text, css or point target.".to_string()),
            );
            mapped
        }
        _ => {
            let has_nth = matches!(record.get("nth"), Some(value) if !value.is_null());
            if has_nth {
                let mut mapped = tagged("error");
                mapped.insert(
                    "message".to_string(),
                    Value::String("On a Chrome tab, a target has no nth: use a ref or a more exact selector.".to_string()),
                );
                mapped
            } else if kind == "css" {
                let mut mapped = tagged("css");
                mapped.insert("selector".to_string(), Value::String(required_text(&record, "selector")?));
                mapped
            } else if kind == "text" {
                let mut mapped = tagged("text");
                mapped.insert("text".to_string(), Value::String(required_text(&record, "text")?));
                mapped
            } else {
                return Err(invalid());
            }
        }
    };
    Ok(Value::Object(out))
}

const EXTENSION_LATE: &str = "The command took too long, and the agent was told that it did not run.";

fn failure_kind(request: &Value) -> Result<Value, String> {
    let code = required_text(request, "code")?;
    let message = required_text(request, "message")?;
    let kind = if message.is_empty() {
        "code"
    } else if code == "failed" {
        "failed"
    } else if code == "timeout" && message != EXTENSION_LATE {
        "message"
    } else {
        "code"
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert("code".to_string(), Value::String(code));
    Ok(Value::Object(out))
}

fn client_command_op(request: &Value) -> Result<Value, String> {
    let tool = required_text(request, "tool")?;
    let tab_id = required_text(request, "tabId")?;
    let person_types_secrets = required_text(request, "personTypesSecrets")?;
    let unsupported = required_text(request, "unsupported")?;
    let error_result = |message: String| {
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(serde_json::json!({ "error": message }).to_string()));
        Ok(Value::Object(out))
    };
    let ok_result = |value: Value| {
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(value.to_string()));
        Ok(Value::Object(out))
    };
    if tool == "submit_secret" || tool == "request_takeover" {
        return error_result(person_types_secrets);
    }
    if let Some(parse_error) = request.get("parseError").and_then(Value::as_str) {
        return error_result(parse_error.to_string());
    }
    let call_tool = required_text(request, "callTool")?;
    let empty_args = Map::new();
    let args = request.get("callArgs").and_then(Value::as_object).unwrap_or(&empty_args);
    let target_error = request.get("targetError").and_then(Value::as_str);
    let target_value = request.get("targetValue").cloned().unwrap_or(Value::Null);
    let field_present = |key: &str| args.contains_key(key) && !args.get(key).is_none_or(Value::is_null);
    let field_text = |key: &str| args.get(key).and_then(Value::as_str).map(|text| text.to_string());
    match call_tool.as_str() {
        "open" => ok_result(serde_json::json!({ "kind": "open", "url": args.get("url").cloned().unwrap_or(Value::Null) })),
        "snapshot" | "close_tab" => ok_result(serde_json::json!({ "kind": call_tool, "tabId": tab_id })),
        "screenshot" => {
            if field_present("ref") {
                error_result("On a Chrome tab, screenshot takes no ref.".to_string())
            } else {
                ok_result(serde_json::json!({ "kind": "screenshot", "tabId": tab_id }))
            }
        }
        "navigate" => {
            if field_present("url") {
                ok_result(serde_json::json!({ "kind": "navigate", "tabId": tab_id, "url": args.get("url").cloned().unwrap_or(Value::Null) }))
            } else if field_present("direction") {
                ok_result(serde_json::json!({ "kind": "navigate", "tabId": tab_id, "direction": args.get("direction").cloned().unwrap_or(Value::Null) }))
            } else {
                error_result("navigate needs url or direction.".to_string())
            }
        }
        "click" => {
            let button = field_text("button").unwrap_or_else(|| "left".to_string());
            let click_count = args.get("clickCount").and_then(Value::as_f64).unwrap_or(1.0);
            if button != "left" || click_count != 1.0 || field_present("modifiers") {
                return error_result("On a Chrome tab, click is one left click.".to_string());
            }
            if let Some(message) = target_error {
                return error_result(message.to_string());
            }
            ok_result(serde_json::json!({ "kind": "click", "tabId": tab_id, "target": target_value }))
        }
        "type" => {
            if !field_present("target") {
                return error_result("On a Chrome tab, type needs a target.".to_string());
            }
            if field_text("mode").as_deref().unwrap_or("replace") != "replace" {
                return error_result("On a Chrome tab, type replaces the text.".to_string());
            }
            if let Some(message) = target_error {
                return error_result(message.to_string());
            }
            ok_result(serde_json::json!({
                "kind": "type",
                "tabId": tab_id,
                "target": target_value,
                "text": args.get("text").cloned().unwrap_or(Value::Null),
                "submit": args.get("submit").and_then(Value::as_bool).unwrap_or(false),
            }))
        }
        "press" => {
            if field_present("target") {
                error_result("On a Chrome tab, press takes no target.".to_string())
            } else {
                ok_result(serde_json::json!({ "kind": "press", "tabId": tab_id, "key": args.get("key").cloned().unwrap_or(Value::Null) }))
            }
        }
        "scroll" => {
            if field_present("target") {
                error_result("On a Chrome tab, scroll takes no target.".to_string())
            } else {
                ok_result(serde_json::json!({
                    "kind": "scroll",
                    "tabId": tab_id,
                    "deltaX": args.get("deltaX").cloned().unwrap_or(Value::from(0)),
                    "deltaY": args.get("deltaY").cloned().unwrap_or(Value::from(0)),
                }))
            }
        }
        "wait_for" => {
            if field_present("target") || field_present("url") || field_present("state") {
                return error_result("On a Chrome tab, wait_for takes text or timeoutMs only.".to_string());
            }
            if field_present("text") {
                return ok_result(serde_json::json!({ "kind": "wait_for", "tabId": tab_id, "text": args.get("text").cloned().unwrap_or(Value::Null) }));
            }
            if !field_present("timeoutMs") {
                return error_result("wait_for needs text or timeoutMs.".to_string());
            }
            ok_result(serde_json::json!({ "kind": "wait_for", "tabId": tab_id, "ms": args.get("timeoutMs").cloned().unwrap_or(Value::Null) }))
        }
        _ => error_result(unsupported),
    }
}

fn tool_result_op(request: &Value) -> Result<Value, String> {
    let mut items: Vec<Value> = Vec::new();
    if let Some(tab) = request.get("tab") {
        if !tab.is_null() {
            let tab_json = serde_json::json!({ "tab": tab }).to_string();
            items.push(serde_json::json!({ "type": "inputText", "text": tab_json }));
        }
    }
    if let Some(text) = request.get("text").and_then(Value::as_str) {
        if !text.is_empty() {
            items.push(serde_json::json!({ "type": "inputText", "text": text }));
        }
    }
    if let Some(image) = request.get("image").and_then(Value::as_str) {
        if !image.is_empty() {
            items.push(serde_json::json!({
                "type": "inputImage",
                "imageUrl": format!("data:image/jpeg;base64,{image}"),
            }));
        }
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(Value::Array(items).to_string()));
    Ok(Value::Object(out))
}

fn cb_op_only_requester(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let count = record.get("count").and_then(Value::as_i64).unwrap_or(0);
    let mut out: Vec<Value> = Vec::new();
    if count == 1 {
        if let Some(first) = record.get("first").and_then(Value::as_str) {
            out.push(Value::String(first.to_string()));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    match record.get("op").and_then(Value::as_str) {
        Some("onlyRequester") => cb_op_only_requester(&request),
        Some("clientTarget") => client_target(&Value::Object(record.clone())),
        Some("failureKind") => failure_kind(&Value::Object(record.clone())),
        Some("clientCommand") => client_command_op(&Value::Object(record.clone())),
        Some("toolResult") => tool_result_op(&Value::Object(record.clone())),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_client_browser_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_client_browser_tools_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
