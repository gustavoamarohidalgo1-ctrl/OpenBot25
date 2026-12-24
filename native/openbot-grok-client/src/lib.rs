use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn gc_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn gc_has_config_key(layer: &Value, key: &str) -> bool {
    let mut parts = key.split('.');
    let first = match parts.next() {
        Some(part) => part,
        None => return false,
    };
    let Some(record) = layer.as_object() else {
        return false;
    };
    if !record.contains_key(first) {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        return true;
    }
    let value = record.get(first).cloned().unwrap_or(Value::Null);
    if !value.is_object() {
        return false;
    }
    gc_has_config_key(&value, &rest.join("."))
}

fn gc_op_feature_environment(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    if record.get("layersNull") == Some(&Value::Bool(true)) {
        return gc_value_result(Value::Object(out));
    }
    let switches = record.get("switches").and_then(Value::as_array).cloned().unwrap_or_default();
    let layers = record.get("layers").and_then(Value::as_array).cloned().unwrap_or_default();
    for switch in &switches {
        let env_set = switch.get("envSet") == Some(&Value::Bool(true));
        let key = switch.get("key").and_then(Value::as_str).unwrap_or("");
        if env_set {
            continue;
        }
        if layers.iter().any(|layer| gc_has_config_key(layer, key)) {
            continue;
        }
        let env_name = switch.get("env").and_then(Value::as_str).unwrap_or("");
        out.insert(env_name.to_string(), Value::String("0".to_string()));
    }
    gc_value_result(Value::Object(out))
}

fn gc_op_mcp_startup_environment(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    if record.get("mcpSet") != Some(&Value::Bool(true)) && record.get("grokSet") != Some(&Value::Bool(true)) {
        out.insert(
            "GROK_MCP_STARTUP_TIMEOUT_SECS".to_string(),
            Value::String(
                record
                    .get("timeoutSecs")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
        );
    }
    gc_value_result(Value::Object(out))
}

fn gc_cent_value(config: &Map<String, Value>, key: &str) -> Option<Option<f64>> {
    let entry = config.get(key)?;
    let Some(record) = entry.as_object() else {
        return Some(None);
    };
    match record.get("val") {
        None => Some(Some(0.0)),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() => Some(Some(value)),
            _ => Some(None),
        },
        Some(_) => Some(None),
    }
}

fn gc_op_credit_usage_percent(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let config = record.get("config").and_then(Value::as_object).cloned().unwrap_or_default();
    let clamp = |value: f64| -> f64 { value.clamp(0.0, 100.0) };
    if config.contains_key("creditUsagePercent") {
        let result = match config.get("creditUsagePercent") {
            Some(Value::Number(number)) => number
                .as_f64()
                .filter(|value| value.is_finite())
                .map(clamp)
                .map(Value::from)
                .unwrap_or(Value::Null),
            _ => Value::Null,
        };
        return gc_value_result(result);
    }
    let limit = gc_cent_value(&config, "monthlyLimit");
    if limit.is_none() || limit == Some(Some(0.0)) {
        return gc_value_result(Value::from(0.0));
    }
    let limit_value = limit.flatten();
    let used = gc_cent_value(&config, "used");
    if limit_value.is_none() || limit_value.map_or(false, |value| value < 0.0) || used == Some(None) {
        return gc_value_result(Value::Null);
    }
    let limit_number = limit_value.unwrap_or(0.0);
    let used_number = used.flatten().unwrap_or(0.0);
    gc_value_result(Value::from(clamp((used_number / limit_number) * 100.0)))
}

fn gc_op_has_config_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let layer = record.get("layer").cloned().unwrap_or(Value::Null);
    let key = record.get("key").and_then(Value::as_str).unwrap_or("");
    gc_value_result(Value::Bool(gc_has_config_key(&layer, key)))
}

fn gc_op_config_layers(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("allRecords") != Some(&Value::Bool(true)) {
        return gc_value_result(Value::Null);
    }
    let layers = record.get("layers").cloned().unwrap_or(Value::Array(Vec::new()));
    gc_value_result(layers)
}

fn gc_op_grok_account(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let email = record.get("email").and_then(Value::as_str);
    let limit = record.get("maxLength").and_then(Value::as_i64).unwrap_or(0);
    let accepted = email.filter(|text| {
        !text.is_empty() && (text.chars().map(|character| character.len_utf16()).sum::<usize>() as i64) <= limit
    });
    let mut out = Map::new();
    out.insert(
        "email".to_string(),
        accepted.map(|text| Value::String(text.to_string())).unwrap_or(Value::Null),
    );
    gc_value_result(Value::Object(out))
}

fn gc_op_near_weekly_duration(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let duration = record.get("durationMins").and_then(Value::as_f64).unwrap_or(f64::NAN);
    gc_value_result(Value::Bool(
        duration.is_finite() && (duration - 10_080.0).abs() <= 10_080.0 * 0.05,
    ))
}

fn gr_op_discovery_files(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out: Vec<Value> = Vec::new();
    if record.get("valid") == Some(&Value::Bool(true)) {
        let sep = text_of("separator");
        out.push(Value::String(format!(
            "{}{}{}{}{}{}",
            text_of("grokHome"),
            sep,
            "sessions",
            sep,
            text_of("encodedCwd"),
            sep,
        ) + text_of("sessionId").as_str()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "grokDiscoverySessionFiles" => gr_op_discovery_files(&request),
        "hasConfigKey" => gc_op_has_config_key(&request),
        "grokConfigLayers" => gc_op_config_layers(&request),
        "grokAccount" => gc_op_grok_account(&request),
        "nearWeeklyDuration" => gc_op_near_weekly_duration(&request),
        "grokFeatureEnvironment" => gc_op_feature_environment(&request),
        "grokMcpStartupEnvironment" => gc_op_mcp_startup_environment(&request),
        "grokCreditUsagePercent" => gc_op_credit_usage_percent(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_grok_client_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_grok_client_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
