use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn valid_account_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 17
        && bytes.first() == Some(&b'a')
        && bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn valid_pool_id(text: &str) -> bool {
    text == "default" || valid_account_id(text)
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn limit_field(record: &Map<String, Value>, key: &str) -> Result<usize, String> {
    let value = record
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    usize::try_from(value).map_err(|_| "invalidRequest".to_string())
}

fn decode_file(record: &Map<String, Value>) -> Result<Value, String> {
    let root = record
        .get("value")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if root.get("version").and_then(Value::as_f64) != Some(1.0) {
        return Err("invalidRequest".to_string());
    }
    let providers = string_list(record, "providers")?;
    let label_max = limit_field(record, "labelMax")?;
    let pool_max = limit_field(record, "poolMax")?;
    let strategy_max = limit_field(record, "strategyMax")?;
    let accounts = root
        .get("accounts")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out_accounts = Vec::new();
    for account in accounts {
        let object = account.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if !valid_account_id(id) {
            return Err("invalidRequest".to_string());
        }
        let provider = object
            .get("provider")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if !providers.iter().any(|known| known == provider) {
            return Err("invalidRequest".to_string());
        }
        let label = match object.get("label") {
            Some(Value::Null) => Value::Null,
            Some(Value::String(text)) if utf16_len(text) <= label_max => Value::String(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        };
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.to_string()));
        entry.insert("provider".to_string(), Value::String(provider.to_string()));
        entry.insert("label".to_string(), label);
        out_accounts.push(Value::Object(entry));
    }
    let labels = root
        .get("defaultLabels")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out_labels = Map::new();
    for (key, value) in labels {
        match value {
            Value::String(text) if utf16_len(text) <= label_max => {
                out_labels.insert(key.clone(), Value::String(text.clone()));
            }
            _ => return Err("invalidRequest".to_string()),
        }
    }
    let mut file = Map::new();
    file.insert("version".to_string(), Value::Number(1.into()));
    file.insert("accounts".to_string(), Value::Array(out_accounts));
    file.insert("defaultLabels".to_string(), Value::Object(out_labels));
    if let Some(pools) = root.get("pools") {
        let pools_object = pools.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let mut out_pools = Map::new();
        for (provider, pool_value) in pools_object {
            let pool = pool_value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
            let left_out = pool
                .get("leftOut")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            if left_out.len() > pool_max {
                return Err("invalidRequest".to_string());
            }
            let mut out_left = Vec::new();
            for item in left_out {
                let text = item.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                if !valid_pool_id(text) {
                    return Err("invalidRequest".to_string());
                }
                out_left.push(Value::String(text.to_string()));
            }
            let mut entry = Map::new();
            entry.insert("leftOut".to_string(), Value::Array(out_left));
            if let Some(strategy) = pool.get("strategy") {
                match strategy {
                    Value::String(text) if utf16_len(text) <= strategy_max => {
                        entry.insert("strategy".to_string(), Value::String(text.clone()));
                    }
                    _ => return Err("invalidRequest".to_string()),
                }
            }
            out_pools.insert(provider.clone(), Value::Object(entry));
        }
        file.insert("pools".to_string(), Value::Object(out_pools));
    }
    if let Some(live) = root.get("liveVoiceAccount") {
        match live {
            Value::String(text) if valid_pool_id(text) => {
                file.insert("liveVoiceAccount".to_string(), Value::String(text.clone()));
            }
            _ => return Err("invalidRequest".to_string()),
        }
    }
    let mut out = Map::new();
    out.insert("file".to_string(), Value::Object(file));
    Ok(Value::Object(out))
}

fn without_pool_account(record: &Map<String, Value>) -> Result<Value, String> {
    let pools = record
        .get("pools")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let account_id = record
        .get("accountId")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out_pools = Map::new();
    for (provider, pool_value) in pools {
        let pool = pool_value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let left_out = pool
            .get("leftOut")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let mut filtered: Vec<Value> = Vec::new();
        for item in left_out {
            let text = item.as_str().ok_or_else(|| "invalidRequest".to_string())?;
            if text != account_id {
                filtered.push(Value::String(text.to_string()));
            }
        }
        let mut entry = Map::new();
        entry.insert("leftOut".to_string(), Value::Array(filtered));
        if let Some(strategy) = pool.get("strategy") {
            let text = strategy.as_str().ok_or_else(|| "invalidRequest".to_string())?;
            entry.insert("strategy".to_string(), Value::String(text.to_string()));
        }
        out_pools.insert(provider.clone(), Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("pools".to_string(), Value::Object(out_pools));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("decodeFile") => decode_file(record),
        Some("withoutPoolAccount") => without_pool_account(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_account_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_account_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
