use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn wr_op_has_receipt(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let found = record.get("rowPresent") == Some(&Value::Bool(true));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("hasWebhookReceipt") {
        return wr_op_has_receipt(&request);
    }
    if record.get("op").and_then(Value::as_str) != Some("route") {
        return Err("invalidRequest".to_string());
    }
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let owner_kind = row.get("owner_kind").and_then(Value::as_str);
    let owner_id = row.get("owner_id").and_then(Value::as_str);
    let (kind, id) = match (owner_kind, owner_id) {
        (Some(kind @ ("agent" | "channel" | "workflow")), Some(id)) => (kind, id),
        _ => return Err("invalidRequest".to_string()),
    };
    let mut owner = Map::new();
    owner.insert("kind".to_string(), Value::String(kind.to_string()));
    owner.insert("id".to_string(), Value::String(id.to_string()));
    let url = match row.get("url") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut route = Map::new();
    route.insert(
        "routeId".to_string(),
        Value::String(required_string(row, "route_id")?),
    );
    route.insert("owner".to_string(), Value::Object(owner));
    route.insert(
        "routineId".to_string(),
        Value::String(required_string(row, "routine_id")?),
    );
    route.insert("url".to_string(), url);
    route.insert(
        "secretCiphertext".to_string(),
        Value::String(required_string(row, "secret_ciphertext")?),
    );
    let mut out = Map::new();
    out.insert("route".to_string(), Value::Object(route));
    Ok(Value::Object(out))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_webhook_route_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_webhook_route_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
