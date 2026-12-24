use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "distinctNames" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut parsed: Vec<(String, String)> = Vec::new();
            for entry in entries {
                let name = entry.get("name").and_then(Value::as_str).ok_or_else(invalid)?;
                let provider_model = entry
                    .get("providerModel")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                parsed.push((name.to_string(), provider_model.to_string()));
            }
            let mut names: Vec<Value> = Vec::new();
            for (name, provider_model) in &parsed {
                let count = parsed.iter().filter(|(other, _)| other == name).count();
                let value = if count > 1 {
                    slice_utf16(&format!("{name} · {provider_model}"), 160)?
                } else {
                    name.clone()
                };
                names.push(Value::String(value));
            }
            let mut result = Map::new();
            result.insert("names".to_string(), Value::Array(names));
            Ok(Value::Object(result))
        }
        "serviceModelsKind" => {
            let listed_present = request.get("listedPresent").and_then(Value::as_bool).unwrap_or(false);
            let has_entries = request.get("hasEntries").and_then(Value::as_bool).unwrap_or(false);
            let kind = if !listed_present {
                "empty"
            } else if has_entries {
                "entries"
            } else {
                "fixed"
            };
            let mut result = Map::new();
            result.insert("kind".to_string(), Value::String(kind.to_string()));
            Ok(Value::Object(result))
        }
        "priceCacheFresh" => {
            let kept_at = request.get("keptAt").and_then(Value::as_f64);
            let now = request.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
            let ttl = request.get("ttl").and_then(Value::as_f64).ok_or_else(invalid)?;
            let fresh = kept_at.is_some_and(|at| now - at < ttl);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(fresh));
            Ok(Value::Object(result))
        }
        "priceEviction" => {
            let size = request.get("size").and_then(Value::as_u64).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(size >= limit && size > 0));
            Ok(Value::Object(result))
        }
        "catalogFresh" => {
            let listed_present = request.get("listedPresent").and_then(Value::as_bool).unwrap_or(false);
            let url_matches = request.get("urlMatches").and_then(Value::as_bool).unwrap_or(false);
            let age_ms = request.get("ageMs").and_then(Value::as_f64).unwrap_or(f64::INFINITY);
            let ttl = request.get("ttl").and_then(Value::as_f64).ok_or_else(invalid)?;
            let fresh = listed_present && url_matches && age_ms < ttl;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(fresh));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_media_catalog_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_media_catalog_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
