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

fn overrides_map(value: &Value) -> Option<Map<String, Value>> {
    match value.get("overrides") {
        Some(Value::Object(record)) => Some(record.clone()),
        Some(Value::Null) | None => Some(Map::new()),
        _ => None,
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "identity" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            let custom_id = field_opt_str(&request, "customId").ok_or_else(|| "invalidRequest".to_string())?;
            let value = if provider == "acp" {
                format!("acp:{}", custom_id.unwrap_or_default())
            } else {
                provider.to_string()
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(result))
        }
        "overridesFor" => {
            let identity = field_str(&request, "identity").ok_or_else(|| "invalidRequest".to_string())?;
            let overrides = overrides_map(&request).ok_or_else(|| "invalidRequest".to_string())?;
            let values = match overrides.get(identity) {
                Some(Value::Object(record)) => Value::Object(record.clone()),
                _ => Value::Object(Map::new()),
            };
            let mut result = Map::new();
            result.insert("values".to_string(), values);
            Ok(Value::Object(result))
        }
        "applyOverride" => {
            let identity = field_str(&request, "identity").ok_or_else(|| "invalidRequest".to_string())?;
            let setting_id = field_str(&request, "settingId").ok_or_else(|| "invalidRequest".to_string())?;
            let present = field_bool(&request, "present").ok_or_else(|| "invalidRequest".to_string())?;
            let mut overrides = overrides_map(&request).ok_or_else(|| "invalidRequest".to_string())?;
            let mut values = match overrides.get(identity) {
                Some(Value::Object(record)) => record.clone(),
                _ => Map::new(),
            };
            if present {
                let value = request.get("value").cloned().ok_or_else(|| "invalidRequest".to_string())?;
                if !matches!(value, Value::String(_) | Value::Bool(_)) {
                    return Err("invalidRequest".to_string());
                }
                values.insert(setting_id.to_string(), value);
            } else {
                values.shift_remove(setting_id);
            }
            if values.is_empty() {
                overrides.shift_remove(identity);
            } else {
                overrides.insert(identity.to_string(), Value::Object(values));
            }
            let mut result = Map::new();
            result.insert("overrides".to_string(), Value::Object(overrides));
            Ok(Value::Object(result))
        }
        "validValue" => {
            let mode = field_str(&request, "mode").ok_or_else(|| "invalidRequest".to_string())?;
            let option_type = field_opt_str(&request, "optionType").ok_or_else(|| "invalidRequest".to_string())?;
            let value_kind = field_str(&request, "valueKind").ok_or_else(|| "invalidRequest".to_string())?;
            let value_string = field_opt_str(&request, "valueString").ok_or_else(|| "invalidRequest".to_string())?;
            let option_values = request
                .get("optionValues")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut choices: Vec<String> = Vec::new();
            for choice in option_values {
                choices.push(
                    choice
                        .as_str()
                        .ok_or_else(|| "invalidRequest".to_string())?
                        .to_string(),
                );
            }
            let valid = match mode {
                "set" => {
                    if option_type.as_deref() == Some("boolean") {
                        value_kind == "boolean"
                    } else {
                        value_kind == "string"
                            && value_string
                                .as_deref()
                                .is_some_and(|text| choices.iter().any(|choice| choice == text))
                    }
                }
                "apply" => {
                    if option_type.as_deref() == Some("boolean") {
                        value_kind == "boolean"
                    } else if option_type.as_deref() == Some("select") {
                        value_kind == "string"
                            && value_string
                                .as_deref()
                                .is_some_and(|text| choices.iter().any(|choice| choice == text))
                    } else {
                        false
                    }
                }
                _ => return Err("invalidRequest".to_string()),
            };
            let mut result = Map::new();
            result.insert("valid".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        "pendingOverrides" => {
            let overrides = overrides_map(&request).ok_or_else(|| "invalidRequest".to_string())?;
            let options = request
                .get("options")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut pending = false;
            for (id, value) in &overrides {
                let current = options
                    .iter()
                    .find(|option| option.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .and_then(|option| option.get("currentValue"));
                if current != Some(value) {
                    pending = true;
                    break;
                }
            }
            let mut result = Map::new();
            result.insert("pending".to_string(), Value::Bool(pending));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_session_settings_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_session_settings_next(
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
