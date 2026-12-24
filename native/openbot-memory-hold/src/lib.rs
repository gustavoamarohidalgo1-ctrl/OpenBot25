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

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn count_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if !value.is_finite() || value.fract() != 0.0 || value < 0.0 {
                return Err(invalid());
            }
            Ok(value)
        }
        _ => Err(invalid()),
    }
}

fn number_or_null(parent: &Value, name: &str) -> Result<Option<f64>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(Some(value))
            } else {
                Err(invalid())
            }
        }
        Some(_) => Err(invalid()),
    }
}

fn drain_gate(request: &Value) -> Result<Value, String> {
    let level = string_field(request, "level")?;
    let mut result = Map::new();
    result.insert("mayDrain".to_string(), Value::Bool(level == "ok"));
    Ok(Value::Object(result))
}

fn turn_limit_choice(request: &Value) -> Result<Value, String> {
    let chosen_kind = string_field(request, "chosenKind")?;
    let chosen_value = number_or_null(request, "chosenValue")?;
    let memory_limit = number_or_null(request, "memoryLimit")?;
    let limit = if chosen_kind == "unlimited" {
        None
    } else {
        chosen_value.or(memory_limit)
    };
    let mut result = Map::new();
    result.insert(
        "limit".to_string(),
        match limit {
            Some(value) => serde_json::Number::from_f64(value)
                .map(Value::Number)
                .ok_or_else(invalid)?,
            None => Value::Null,
        },
    );
    Ok(Value::Object(result))
}

fn sampled_plan(request: &Value) -> Result<Value, String> {
    let level = string_field(request, "level")?;
    let critical_released = bool_field(request, "criticalReleased")?;
    let releasing = bool_field(request, "releasing")?;
    let told_count = count_field(request, "toldCount")?;
    let critical = level == "critical" && !critical_released;
    let release_quiet = !releasing && level != "ok";
    let release_idle = release_quiet && (critical || told_count > 0.0);
    let mut result = Map::new();
    result.insert("critical".to_string(), Value::Bool(critical));
    result.insert("releaseQuiet".to_string(), Value::Bool(release_quiet));
    result.insert("releaseIdle".to_string(), Value::Bool(release_idle));
    result.insert(
        "resetReleaseFailed".to_string(),
        Value::Bool(level == "ok"),
    );
    result.insert(
        "clearTold".to_string(),
        Value::Bool(level == "ok" && told_count > 0.0),
    );
    Ok(Value::Object(result))
}

fn told_decision(request: &Value) -> Result<Value, String> {
    let already_told = bool_field(request, "alreadyTold")?;
    let mut result = Map::new();
    result.insert("emit".to_string(), Value::Bool(!already_told));
    Ok(Value::Object(result))
}

fn notice_suppressed(request: &Value) -> Result<Value, String> {
    let release_failed = bool_field(request, "releaseFailed")?;
    let critical = bool_field(request, "critical")?;
    let mut result = Map::new();
    result.insert(
        "suppressed".to_string(),
        Value::Bool(release_failed && !critical),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "drainGate" => drain_gate(&request),
        "turnLimitChoice" => turn_limit_choice(&request),
        "sampledPlan" => sampled_plan(&request),
        "toldDecision" => told_decision(&request),
        "noticeSuppressed" => notice_suppressed(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_memory_hold_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_memory_hold_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
