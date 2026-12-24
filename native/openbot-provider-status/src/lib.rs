use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn failure_status(request: &Value) -> Result<Value, String> {
    let is_sign_in = field_bool(request, "isSignIn").ok_or_else(|| "invalidRequest".to_string())?;
    let is_codex = field_bool(request, "isCodex").ok_or_else(|| "invalidRequest".to_string())?;
    let codex_code = field_opt_str(request, "codexCode").ok_or_else(|| "invalidRequest".to_string())?;
    let provider = field_str(request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
    let version = field_opt_str(request, "version").ok_or_else(|| "invalidRequest".to_string())?;
    let message = field_str(request, "message").ok_or_else(|| "invalidRequest".to_string())?;
    let (state, out_version) = if is_sign_in {
        ("sign-in-required", version.clone())
    } else if is_codex && codex_code.as_deref() == Some("timeout") {
        ("error", version.clone())
    } else if is_codex && codex_code.as_deref() == Some("outdated") {
        ("outdated", version.clone())
    } else if is_codex && codex_code.as_deref() == Some("missing") && provider != "codex" && provider != "claude" {
        ("not-installed", None)
    } else {
        ("error", version.clone())
    };
    let mut result = Map::new();
    result.insert("state".to_string(), Value::String(state.to_string()));
    result.insert("version".to_string(), out_version.map_or(Value::Null, Value::String));
    result.insert("message".to_string(), Value::String(message.to_string()));
    Ok(Value::Object(result))
}

fn set_status(statuses: &mut Vec<Value>, provider: &str, patch: &Map<String, Value>) {
    let mut entry = Map::new();
    entry.insert("id".to_string(), Value::String(provider.to_string()));
    for (key, value) in patch {
        entry.insert(key.clone(), value.clone());
    }
    let entry_value = Value::Object(entry);
    match statuses
        .iter()
        .position(|existing| existing.get("id").and_then(Value::as_str) == Some(provider))
    {
        Some(index) => statuses[index] = entry_value,
        None => statuses.push(entry_value),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "failureStatus" => failure_status(&request),
        "setStatus" | "updateStatus" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            let patch = request
                .get("patch")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut statuses: Vec<Value> = match request.get("statuses") {
                Some(Value::Null) | None => Vec::new(),
                Some(Value::Array(items)) => items.clone(),
                _ => return Err("invalidRequest".to_string()),
            };
            set_status(&mut statuses, provider, patch);
            let mut result = Map::new();
            result.insert("statuses".to_string(), Value::Array(statuses));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_status_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_status_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
