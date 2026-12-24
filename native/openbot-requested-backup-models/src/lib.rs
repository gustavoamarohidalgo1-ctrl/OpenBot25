use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn choice_key(choice: &Map<String, Value>) -> (String, String, String) {
    let text = |key: &str| choice.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let account = text("providerAccountId");
    (
        text("provider"),
        text("model"),
        if account.is_empty() {
            "default".to_string()
        } else {
            account
        },
    )
}

fn backup_models(input: &Map<String, Value>) -> Result<Value, String> {
    if input.get("requestPresent").and_then(Value::as_bool) != Some(true) {
        return Ok(Value::Null);
    }
    let automatic = input.get("automatic").and_then(Value::as_bool).unwrap_or(false);
    let own = input
        .get("own")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let own_key = choice_key(own);
    let items = input
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut order: Vec<Value> = Vec::new();
    let mut order_keys: Vec<(String, String, String)> = Vec::new();
    for item in items {
        let Some(record) = item.as_object() else {
            return Err("invalidRequest".to_string());
        };
        if record.get("accountErrorProvider").and_then(Value::as_str).is_some() {
            if let Some(kept) = record.get("keptSaved").filter(|value| !value.is_null()) {
                let Some(kept_record) = kept.as_object() else {
                    return Err("invalidRequest".to_string());
                };
                let key = choice_key(kept_record);
                if key != own_key && !order_keys.contains(&key) {
                    order_keys.push(key);
                    order.push(kept.clone());
                }
                continue;
            }
            let mut out = Map::new();
            out.insert(
                "errorProvider".to_string(),
                Value::String(
                    record
                        .get("accountErrorProvider")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            return Ok(Value::Object(out));
        }
        let choice = record
            .get("choice")
            .and_then(Value::as_object)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let key = choice_key(choice);
        if key != own_key && !order_keys.contains(&key) {
            order_keys.push(key);
            order.push(Value::Object(choice.clone()));
        }
    }
    if !automatic && order.is_empty() {
        return Ok(Value::Null);
    }
    let mut out = Map::new();
    out.insert("automatic".to_string(), Value::Bool(automatic));
    out.insert("order".to_string(), Value::Array(order));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "requestedBackupModelsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(backup_models(input)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_requested_backup_models_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_requested_backup_models_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
