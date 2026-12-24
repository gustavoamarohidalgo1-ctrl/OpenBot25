use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn finite_number(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64().filter(|number| number.is_finite()),
        _ => None,
    }
}

fn get_string(record: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    match record.and_then(|record| record.get(key)) {
        Some(Value::String(text)) => Option::Some(text.clone()),
        _ => None,
    }
}

fn truthy_json(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64().map(|number| number != 0.0).unwrap_or(false),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn slice_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn normalize_window(value: Option<&Value>) -> Value {
    let Some(used) = value.and_then(|window| {
        let record = window.as_object();
        finite_number(record.and_then(|record| record.get("usedPercent")))
    }) else {
        return Value::Null;
    };
    let record = value.and_then(Value::as_object);
    let mut window = Map::new();
    window.insert(
        "usedPercent".to_string(),
        Value::Number(serde_json::Number::from_f64(used.clamp(0.0, 100.0)).unwrap_or_else(|| 0.into())),
    );
    let duration = record.and_then(|record| finite_number(record.get("windowDurationMins")));
    window.insert(
        "windowDurationMins".to_string(),
        duration.and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null),
    );
    let resets = record.and_then(|record| finite_number(record.get("resetsAt")));
    window.insert(
        "resetsAt".to_string(),
        resets.and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null),
    );
    Value::Object(window)
}

#[derive(Clone)]
struct LimitEntry {
    key: String,
    record: Map<String, Value>,
}

fn normalize_limit(entry: &LimitEntry) -> Result<Value, String> {
    let id = match entry.record.get("limitId") {
        Some(Value::String(text)) => text.clone(),
        None | Some(Value::Null) => entry.key.clone(),
        Some(_) => return Err(invalid()),
    };
    let mut limit = Map::new();
    limit.insert("id".to_string(), Value::String(id));
    limit.insert(
        "primary".to_string(),
        normalize_window(entry.record.get("primary")),
    );
    limit.insert(
        "secondary".to_string(),
        normalize_window(entry.record.get("secondary")),
    );
    if entry.record.contains_key("credits") {
        let available = match entry.record.get("credits").and_then(Value::as_object) {
            Some(credits) => matches!(credits.get("available"), Some(Value::Bool(true))),
            None => false,
        };
        limit.insert("creditsAvailable".to_string(), Value::Bool(available));
    }
    Ok(Value::Object(limit))
}

fn normalize_group(group: &Value, max_groups: usize, identifier_limit: usize) -> Result<Value, String> {
    let Value::Object(record) = group else { return Err(invalid()) };
    let name = match record.get("name") {
        Some(Value::String(text)) => slice_chars(text, identifier_limit),
        _ => return Err(invalid()),
    };
    let models_raw = match record.get("models") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut models: Vec<Value> = Vec::new();
    for model in models_raw.iter().take(max_groups) {
        match model {
            Value::String(text) => models.push(Value::String(slice_chars(text, identifier_limit))),
            _ => return Err(invalid()),
        }
    }
    let mut normalized = Map::new();
    normalized.insert("name".to_string(), Value::String(name));
    normalized.insert("models".to_string(), Value::Array(models));
    normalized.insert(
        "primary".to_string(),
        normalize_window(record.get("primary")),
    );
    normalized.insert(
        "secondary".to_string(),
        normalize_window(record.get("secondary")),
    );
    Ok(Value::Object(normalized))
}

fn parse_entry(key: &str, value: &Value) -> LimitEntry {
    LimitEntry {
        key: key.to_string(),
        record: value.as_object().cloned().unwrap_or_default(),
    }
}

fn normalize_account_usage(request: &Value) -> Result<Value, String> {
    let max_groups = match request.get("maxGroups") {
        Some(Value::Number(number)) => usize::try_from(number.as_u64().ok_or_else(invalid)?).map_err(|_| invalid())?,
        _ => return Err(invalid()),
    };
    let identifier_limit = match request.get("identifierLimit") {
        Some(Value::Number(number)) => usize::try_from(number.as_u64().ok_or_else(invalid)?).map_err(|_| invalid())?,
        _ => return Err(invalid()),
    };
    let model = match request.get("model") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Option::Some(text.clone()),
        Some(_) => return Err(invalid()),
    };
    let rate_limits = request.get("rateLimits").and_then(Value::as_object);
    let mut entries: Vec<LimitEntry> = Vec::new();
    if let Some(by_id) = rate_limits.and_then(|record| record.get("rateLimitsByLimitId"))
        && truthy_json(by_id)
        && let Some(by_id_record) = by_id.as_object()
    {
        for (key, value) in by_id_record {
            if truthy_json(value) {
                entries.push(parse_entry(key, value));
            }
        }
    }
    let fallback: Option<LimitEntry> = rate_limits
        .and_then(|record| record.get("rateLimits"))
        .filter(|value| truthy_json(value))
        .map(|value| {
            let fallback_id = match value.as_object().and_then(|record| record.get("limitId")) {
                Some(Value::String(text)) => text.clone(),
                _ => "codex".to_string(),
            };
            LimitEntry {
                key: fallback_id,
                record: value.as_object().cloned().unwrap_or_default(),
            }
        });
    let selected: Vec<LimitEntry> = match &model {
        Some(model_text) if !model_text.is_empty() => {
            let normalized_model = model_text.trim().to_lowercase();
            let specific: Vec<LimitEntry> = entries
                .iter()
                .filter(|entry| {
                    ["limitName", "normalModelSlug"].iter().any(|field| {
                        get_string(Option::Some(&entry.record), field)
                            .is_some_and(|candidate| candidate.trim().to_lowercase() == normalized_model)
                    })
                })
                .cloned()
                .collect();
            if !specific.is_empty() {
                specific
            } else if let Some(fallback_entry) = &fallback {
                vec![fallback_entry.clone()]
            } else {
                entries
                    .iter()
                    .filter(|entry| {
                        entry.key == "codex"
                            || get_string(Option::Some(&entry.record), "limitId").as_deref() == Option::Some("codex")
                    })
                    .cloned()
                    .collect()
            }
        }
        _ => match &fallback {
            Some(fallback_entry) => vec![fallback_entry.clone()],
            None => entries.clone(),
        },
    };
    let mut limits: Vec<Value> = Vec::new();
    for entry in &selected {
        limits.push(normalize_limit(entry)?);
    }
    let groups: Vec<Value> = match rate_limits.and_then(|record| record.get("groups")) {
        Some(Value::Array(items)) => {
            let mut normalized_groups = Vec::new();
            for group in items.iter().take(max_groups) {
                normalized_groups.push(normalize_group(group, max_groups, identifier_limit)?);
            }
            normalized_groups
        }
        _ => Vec::new(),
    };
    if !groups.is_empty()
        && limits.len() == 1
        && let Some(Value::Object(limit)) = limits.first_mut()
    {
        limit.insert("groups".to_string(), Value::Array(groups.clone()));
    }
    if let Some(shared_text) = rate_limits
        .and_then(|record| record.get("sharedQuotaWith"))
        .filter(|value| truthy_json(value))
        .and_then(Value::as_str)
        .map(str::to_string)
        && limits.len() == 1
        && let Some(Value::Object(limit)) = limits.first_mut()
    {
        limit.insert("sharedQuotaWith".to_string(), Value::String(shared_text));
    }
    let tertiary = normalize_window(rate_limits.and_then(|record| record.get("tertiary")));
    if !tertiary.is_null()
        && limits.len() == 1
        && let Some(Value::Object(limit)) = limits.first_mut()
    {
        limit.insert("tertiary".to_string(), tertiary);
    }
    let mut result = Map::new();
    result.insert("limits".to_string(), Value::Array(limits));
    Ok(Value::Object(result))
}

fn window_resets(values: &[Value]) -> Vec<f64> {
    values
        .iter()
        .filter_map(|value| value.as_object())
        .filter_map(|record| finite_number(record.get("resetsAt")))
        .collect()
}

fn limit_windows(limit: &Map<String, Value>) -> Vec<Value> {
    let mut windows: Vec<Value> = Vec::new();
    for field in ["primary", "secondary", "tertiary"] {
        if let Some(value) = limit.get(field) {
            windows.push(value.clone());
        }
    }
    if let Some(Value::Array(groups)) = limit.get("groups") {
        for group in groups {
            if let Some(record) = group.as_object() {
                for field in ["primary", "secondary", "tertiary"] {
                    if let Some(value) = record.get(field) {
                        windows.push(value.clone());
                    }
                }
            }
        }
    }
    windows
}

fn parse_limit(request: &Value) -> Result<Map<String, Value>, String> {
    match request.get("limit") {
        Some(Value::Object(record)) => Ok(record.clone()),
        _ => Err(invalid()),
    }
}

fn required_f64(request: &Value, field: &str) -> Result<f64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn usage_window_has_reset(request: &Value) -> Result<Value, String> {
    let limit = parse_limit(request)?;
    let now = required_f64(request, "nowSeconds")?;
    let found = window_resets(&limit_windows(&limit))
        .iter()
        .any(|resets_at| *resets_at <= now);
    let mut result = Map::new();
    result.insert("hasReset".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn usage_window_reset_since(request: &Value) -> Result<Value, String> {
    let limit = parse_limit(request)?;
    let now = required_f64(request, "nowSeconds")?;
    let since = required_f64(request, "sinceSeconds")?;
    let found = window_resets(&limit_windows(&limit))
        .iter()
        .any(|resets_at| *resets_at > since && *resets_at <= now);
    let mut result = Map::new();
    result.insert("resetSince".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn finite_number_or_null(request: &Value) -> Result<Value, String> {
    let is_number = match request.get("isNumber") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let value = if is_number {
        finite_number(request.get("value"))
    } else {
        None
    };
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn au_utf16_slice(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16_lossy(&units[..limit.min(units.len())])
}

fn au_normalize_window(window: &Value) -> Value {
    let Some(used) = window.get("usedPercent").and_then(Value::as_f64).filter(|value| value.is_finite()) else {
        return Value::Null;
    };
    let mut out = Map::new();
    out.insert("usedPercent".to_string(), Value::from(used.clamp(0.0, 100.0)));
    out.insert(
        "windowDurationMins".to_string(),
        window
            .get("windowDurationMins")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    out.insert(
        "resetsAt".to_string(),
        window
            .get("resetsAt")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    Value::Object(out)
}

fn au_op_normalize_usage_group(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let limit = record.get("identifierLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let max_groups = record.get("maxGroups").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let models: Vec<Value> = record
        .get("models")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .take(max_groups)
                .filter_map(Value::as_str)
                .map(|model| Value::String(au_utf16_slice(model, limit)))
                .collect()
        })
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "name".to_string(),
        Value::String(au_utf16_slice(record.get("name").and_then(Value::as_str).unwrap_or(""), limit)),
    );
    out.insert("models".to_string(), Value::Array(models));
    out.insert(
        "primary".to_string(),
        record.get("primary").map_or(Value::Null, au_normalize_window),
    );
    out.insert(
        "secondary".to_string(),
        record.get("secondary").map_or(Value::Null, au_normalize_window),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn au_op_opencode_usage_window(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("decodedOk") != Some(&Value::Bool(true)) {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let percent = record.get("percent").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert("usedPercent".to_string(), Value::from(percent.clamp(0.0, 100.0)));
    out.insert(
        "windowDurationMins".to_string(),
        record.get("windowDurationMins").and_then(Value::as_i64).map(Value::from).unwrap_or(Value::Null),
    );
    out.insert(
        "resetsAt".to_string(),
        record
            .get("resetsMs")
            .and_then(Value::as_f64)
            .map(|ms| Value::from(ms / 1_000.0))
            .unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "opencodeUsageWindow" => au_op_opencode_usage_window(&request),
        "normalizeUsageGroup" => au_op_normalize_usage_group(&request),
        "selectModelIndices" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let fallback_index = request.get("fallbackIndex").and_then(Value::as_i64);
            let mut specific: Vec<Value> = Vec::new();
            let mut codex: Vec<Value> = Vec::new();
            for (index, entry) in entries.iter().enumerate() {
                if entry.get("nameMatches").and_then(Value::as_bool) == Some(true)
                    || entry.get("slugMatches").and_then(Value::as_bool) == Some(true)
                {
                    specific.push(Value::from(index as u64));
                }
                if entry.get("isCodex").and_then(Value::as_bool) == Some(true) {
                    codex.push(Value::from(index as u64));
                }
            }
            let indices = if !specific.is_empty() {
                specific
            } else if let Some(fallback) = fallback_index {
                vec![Value::from(fallback)]
            } else {
                codex
            };
            let mut result = Map::new();
            result.insert("indices".to_string(), Value::Array(indices));
            Ok(Value::Object(result))
        }
        "normalizeWindow" => {
            let used = request.get("usedPercent").and_then(Value::as_f64);
            match used {
                None => {
                    let mut result = Map::new();
                    result.insert("window".to_string(), Value::Null);
                    Ok(Value::Object(result))
                }
                Some(used) => {
                    let mut window = Map::new();
                    window.insert("usedPercent".to_string(), serde_json::json!(used.clamp(0.0, 100.0)));
                    window.insert(
                        "windowDurationMins".to_string(),
                        request.get("windowDurationMins").cloned().unwrap_or(Value::Null),
                    );
                    window.insert(
                        "resetsAt".to_string(),
                        request.get("resetsAt").cloned().unwrap_or(Value::Null),
                    );
                    let mut result = Map::new();
                    result.insert("window".to_string(), Value::Object(window));
                    Ok(Value::Object(result))
                }
            }
        }
        "limitIdPick" => {
            let limit_id = request.get("limitId").and_then(Value::as_str);
            let entry_id = request
                .get("entryId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(limit_id.unwrap_or(entry_id).to_string()),
            );
            Ok(Value::Object(result))
        }
        "normalizeAccountUsage" => normalize_account_usage(&request),
        "usageWindowHasReset" => usage_window_has_reset(&request),
        "usageWindowResetSince" => usage_window_reset_since(&request),
        "finiteNumberOrNull" => finite_number_or_null(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_account_usage_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_account_usage_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
