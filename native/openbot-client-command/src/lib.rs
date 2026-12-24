use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn error_outcome(text: &str) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("error".to_string()));
    out.insert("text".to_string(), Value::String(text.to_string()));
    Value::Object(out)
}

fn command_outcome(command: Value) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("command".to_string()));
    out.insert("command".to_string(), command);
    Value::Object(out)
}

fn base_command(kind: &str, tab_id: &str) -> Map<String, Value> {
    let mut command = Map::new();
    command.insert("kind".to_string(), Value::String(kind.to_string()));
    command.insert("tabId".to_string(), Value::String(tab_id.to_string()));
    command
}

fn client_command(input: &Map<String, Value>) -> Value {
    let tool = input.get("tool").and_then(Value::as_str).unwrap_or("");
    let tab_id = input.get("tabId").and_then(Value::as_str).unwrap_or("");
    let person_text = input.get("personText").and_then(Value::as_str).unwrap_or("");
    let unsupported = input.get("unsupported").and_then(Value::as_str).unwrap_or("");
    if tool == "submit_secret" || tool == "request_takeover" {
        return error_outcome(person_text);
    }
    if let Some(message) = input.get("parseError").and_then(Value::as_str) {
        return error_outcome(message);
    }
    let call_tool = input.get("callTool").and_then(Value::as_str).unwrap_or("");
    let args = input.get("args").and_then(Value::as_object);
    let field = |key: &str| -> Option<Value> { args.and_then(|record| record.get(key)).cloned() };
    let present = |key: &str| field(key).is_some();
    let text_field = |key: &str| -> String {
        field(key)
            .and_then(|value| value.as_str().map(|text| text.to_string()))
            .unwrap_or_default()
    };
    let target_is_string = input.get("targetIsString").and_then(Value::as_bool).unwrap_or(false);
    let target_value = input.get("targetValue").cloned().unwrap_or(Value::Null);
    let target_outcome = |input: &Map<String, Value>| -> Option<Value> {
        if input.get("targetIsString").and_then(Value::as_bool) == Some(true) {
            return Some(error_outcome(
                input
                    .get("targetValue")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            ));
        }
        if let Some(message) = input.get("targetError").and_then(Value::as_str) {
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String("throw".to_string()));
            out.insert("text".to_string(), Value::String(message.to_string()));
            return Some(Value::Object(out));
        }
        None
    };
    match call_tool {
        "open" => {
            let mut command = Map::new();
            command.insert("kind".to_string(), Value::String("open".to_string()));
            command.insert("url".to_string(), field("url").unwrap_or(Value::Null));
            command_outcome(Value::Object(command))
        }
        "snapshot" | "close_tab" => command_outcome(Value::Object(base_command(call_tool, tab_id))),
        "screenshot" => {
            if present("ref") {
                error_outcome("On a Chrome tab, screenshot takes no ref.")
            } else {
                command_outcome(Value::Object(base_command("screenshot", tab_id)))
            }
        }
        "navigate" => {
            if present("url") {
                let mut command = base_command("navigate", tab_id);
                command.insert("url".to_string(), field("url").unwrap_or(Value::Null));
                command_outcome(Value::Object(command))
            } else if present("direction") {
                let mut command = base_command("navigate", tab_id);
                command.insert("direction".to_string(), field("direction").unwrap_or(Value::Null));
                command_outcome(Value::Object(command))
            } else {
                error_outcome("navigate needs url or direction.")
            }
        }
        "click" => {
            let button = field("button").and_then(|value| value.as_str().map(|text| text.to_string()));
            let click_count = field("clickCount").and_then(|value| value.as_f64());
            let has_modifiers = present("modifiers");
            if button.as_deref().unwrap_or("left") != "left" || click_count.unwrap_or(1.0) != 1.0 || has_modifiers {
                return error_outcome("On a Chrome tab, click is one left click.");
            }
            if let Some(outcome) = target_outcome(input) {
                return outcome;
            }
            let _ = target_is_string;
            let mut command = base_command("click", tab_id);
            command.insert("target".to_string(), target_value);
            command_outcome(Value::Object(command))
        }
        "type" => {
            if !present("target") {
                return error_outcome("On a Chrome tab, type needs a target.");
            }
            let mode = field("mode").and_then(|value| value.as_str().map(|text| text.to_string()));
            if mode.as_deref().unwrap_or("replace") != "replace" {
                return error_outcome("On a Chrome tab, type replaces the text.");
            }
            if let Some(outcome) = target_outcome(input) {
                return outcome;
            }
            let mut command = base_command("type", tab_id);
            command.insert("target".to_string(), target_value);
            command.insert("text".to_string(), field("text").unwrap_or(Value::Null));
            command.insert(
                "submit".to_string(),
                Value::Bool(field("submit").and_then(|value| value.as_bool()).unwrap_or(false)),
            );
            command_outcome(Value::Object(command))
        }
        "press" => {
            if present("target") {
                error_outcome("On a Chrome tab, press takes no target.")
            } else {
                let mut command = base_command("press", tab_id);
                command.insert("key".to_string(), field("key").unwrap_or(Value::Null));
                command_outcome(Value::Object(command))
            }
        }
        "scroll" => {
            if present("target") {
                error_outcome("On a Chrome tab, scroll takes no target.")
            } else {
                let mut command = base_command("scroll", tab_id);
                command.insert(
                    "deltaX".to_string(),
                    field("deltaX").unwrap_or_else(|| Value::from(0)),
                );
                command.insert(
                    "deltaY".to_string(),
                    field("deltaY").unwrap_or_else(|| Value::from(0)),
                );
                command_outcome(Value::Object(command))
            }
        }
        "wait_for" => {
            if present("target") || present("url") || present("state") {
                return error_outcome("On a Chrome tab, wait_for takes text or timeoutMs only.");
            }
            if present("text") {
                let mut command = base_command("wait_for", tab_id);
                command.insert("text".to_string(), field("text").unwrap_or(Value::Null));
                return command_outcome(Value::Object(command));
            }
            if !present("timeoutMs") {
                return error_outcome("wait_for needs text or timeoutMs.");
            }
            let mut command = base_command("wait_for", tab_id);
            command.insert("ms".to_string(), field("timeoutMs").unwrap_or(Value::Null));
            command_outcome(Value::Object(command))
        }
        _ => {
            let _ = text_field("unused");
            error_outcome(unsupported)
        }
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "clientCommandAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(client_command(input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_client_command_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_client_command_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
