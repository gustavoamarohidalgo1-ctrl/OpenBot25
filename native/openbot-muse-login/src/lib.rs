use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn strip_meta_entries(entries: &[Value]) -> Result<Value, String> {
    let owned = Value::Array(entries.to_vec());
    let Some(items) = owned.as_array() else {
        return Err("invalidRequest".to_string());
    };
    let mut kept: Vec<Value> = Vec::new();
    for item in items {
        let Some(pair) = item.as_array() else {
            return Err("invalidRequest".to_string());
        };
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let Some(key) = pair[0].as_str() else {
            return Err("invalidRequest".to_string());
        };
        if pair[1].as_str().is_none() {
            return Err("invalidRequest".to_string());
        }
        if key.to_uppercase() != "META_API_KEY" {
            kept.push(item.clone());
        }
    }
    Ok(Value::Array(kept))
}

fn account_decision(state: &str, credential_required: bool, label: Option<&str>) -> Value {
    let mut out = Map::new();
    out.insert(
        "authenticated".to_string(),
        Value::Bool(state != "loggedOut" || !credential_required),
    );
    let email = if state == "accountLogin" {
        match label {
            Some(text) => Value::String(text.to_string()),
            None => Value::Null,
        }
    } else {
        Value::Null
    };
    out.insert("email".to_string(), email);
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "stripMetaApiKeyEntries" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(strip_meta_entries(entries)?)
        }
        "isHttpsDecision" => {
            let can_parse = request.get("canParse").and_then(Value::as_bool).unwrap_or(false);
            let protocol = request.get("protocol").and_then(Value::as_str);
            bool_result(can_parse && protocol == Some("https:"))
        }
        "accountDecision" => {
            let state = field_str(&request, "state").ok_or_else(|| "invalidRequest".to_string())?;
            let credential_required = request
                .get("credentialRequired")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let label = request.get("label").and_then(Value::as_str);
            value_result(account_decision(state, credential_required, label))
        }
        "loginOutcomeGranted" => {
            let outcome = field_str(&request, "outcome").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(outcome == "granted")
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_muse_login_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_muse_login_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
