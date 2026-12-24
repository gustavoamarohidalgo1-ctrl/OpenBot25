use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn ce_op_added_endpoint_models(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut added: Vec<Value> = Vec::new();
    if record.get("endpointsEmpty") != Some(&Value::Bool(true)) {
        if let Some(options) = record.get("options").and_then(Value::as_array) {
            for (index, option) in options.iter().enumerate() {
                let separator = option
                    .get("separatorIndex")
                    .and_then(Value::as_f64)
                    .unwrap_or(-1.0);
                if !flag_of(option, "isCustomHarness")
                    || separator <= 0.0
                    || !flag_of(option, "endpointMatches")
                    || flag_of(option, "alreadySaved")
                    || flag_of(option, "inUseHas")
                {
                    continue;
                }
                added.push(Value::from(index));
            }
        }
    }
    let mut out = Map::new();
    out.insert("addedIndices".to_string(), Value::Array(added));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "addedEndpointModels" => ce_op_added_endpoint_models(&request),
        "savesModel" => {
            let saved = string_array(&request, "saved")?;
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            let efforts = string_array(&request, "efforts")?;
            let result = if saved.iter().any(|candidate| candidate == id) {
                true
            } else {
                match id.rfind('/') {
                    Some(separator) if separator > 0 => {
                        efforts.iter().any(|effort| effort == &id[separator + 1..])
                            && saved.iter().any(|candidate| candidate == &id[..separator])
                    }
                    _ => false,
                }
            };
            bool_result(result)
        }
        "endpointOfModel" => {
            let model = field_str(&request, "model").ok_or_else(invalid)?;
            let result = match model.find('/') {
                Some(separator) if separator > 0 => Some(model[..separator].to_string()),
                _ => None,
            };
            nullable_string_result(result)
        }
        "isCustomAgentDefaultModel" => {
            let model = field_str(&request, "model").ok_or_else(invalid)?;
            let default_model = field_str(&request, "defaultModel").ok_or_else(invalid)?;
            let rest = match model.find('/') {
                Some(separator) => &model[separator + 1..],
                None => model,
            };
            bool_result(rest == default_model)
        }
        "sameCustomAgent" => {
            let first = field_str(&request, "firstId");
            let second = field_str(&request, "secondId");
            bool_result(first.is_some() && first == second)
        }
        "effortVariant" => {
            let models = request
                .get("models")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let model_id = field_str(&request, "modelId").ok_or_else(invalid)?;
            let mut found: Option<Map<String, Value>> = None;
            for (index, model) in models.iter().enumerate() {
                let Some(record) = model.as_object() else {
                    continue;
                };
                if record.get("reasoningEffortConfigurable") == Some(&Value::Bool(false)) {
                    continue;
                }
                let Some(id) = record.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let prefix = format!("{id}-");
                let Some(suffix) = model_id.strip_prefix(&prefix) else {
                    continue;
                };
                let efforts = match record.get("supportedReasoningEfforts") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect::<Vec<String>>(),
                    _ => Vec::new(),
                };
                if let Some(effort) = efforts.iter().find(|candidate| candidate.as_str() == suffix) {
                    let mut out = Map::new();
                    out.insert("index".to_string(), Value::from(index as u64));
                    out.insert("effort".to_string(), Value::String(effort.clone()));
                    found = Some(out);
                    break;
                }
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, Value::Object),
            );
            Ok(Value::Object(result))
        }
        "effortInModelId" => {
            let model_id = field_str(&request, "modelId").ok_or_else(invalid)?;
            let efforts = string_array(&request, "efforts")?;
            let lowered = model_id.to_lowercase();
            let result = lowered
                .split(['-', '_'])
                .rev()
                .find(|part| efforts.iter().any(|effort| effort == part))
                .map(str::to_string);
            nullable_string_result(result)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_custom_endpoints_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_custom_endpoints_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
