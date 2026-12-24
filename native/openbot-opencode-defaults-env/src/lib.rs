use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn defaults_decision(
    has_state_dir: bool,
    has_config_env: bool,
    rules_present: bool,
    rule_layer_null: bool,
    second_major: bool,
    asks: bool,
) -> Value {
    let mut out = Map::new();
    if !has_state_dir || has_config_env {
        out.insert("returnEmpty".to_string(), Value::Bool(true));
        out.insert("fileChoice".to_string(), Value::String("none".to_string()));
        return Value::Object(out);
    }
    let layer_present = if rules_present && second_major {
        true
    } else {
        rules_present && !rule_layer_null
    };
    out.insert("returnEmpty".to_string(), Value::Bool(!layer_present));
    let choice = if !layer_present {
        "none"
    } else if asks {
        "approval"
    } else {
        "default"
    };
    out.insert("fileChoice".to_string(), Value::String(choice.to_string()));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "defaultsEnvDecision" => {
            let decision = defaults_decision(
                bool_field(&request, "hasStateDir"),
                bool_field(&request, "hasConfigEnv"),
                bool_field(&request, "rulesPresent"),
                bool_field(&request, "ruleLayerNull"),
                bool_field(&request, "secondMajor"),
                bool_field(&request, "asksBeforeChanges"),
            );
            value_result(decision)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_opencode_defaults_env_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_opencode_defaults_env_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
