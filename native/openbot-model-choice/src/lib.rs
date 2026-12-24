use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}


fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}


fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}


fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}


fn parse_models(request: &Value) -> Result<Vec<(String, String)>, String> {
    let raw = match request.get("models") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut models = Vec::with_capacity(raw.len());
    for item in raw {
        let Value::Object(record) = item else { return Err(invalid()) };
        let provider = match record.get("provider") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let id = match record.get("id") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        models.push((provider, id));
    }
    Ok(models)
}


fn index_result(index: Option<usize>) -> Value {
    let mut result = Map::new();
    match index {
        Some(value) => {
            result.insert("kind".to_string(), Value::String("found".to_string()));
            result.insert("index".to_string(), Value::Number(value.into()));
        }
        None => {
            result.insert("kind".to_string(), Value::String("none".to_string()));
        }
    }
    Value::Object(result)
}


fn find_model(models: &[(String, String)], provider: &str, id: &str) -> Option<usize> {
    models
        .iter()
        .position(|(candidate_provider, candidate_id)| candidate_provider == provider && candidate_id == id)
}


fn starting_model(request: &Value) -> Result<Value, String> {
    let provider = required_string(request, "provider")?;
    let preference_provider = required_string(request, "preferenceProvider")?;
    let preference_model = optional_string(request, "preferenceModel")?;
    let default_model = required_string(request, "defaultModel")?;
    let models = parse_models(request)?;
    let chosen = match &preference_model {
        Some(model_id) if provider == preference_provider => find_model(&models, &provider, model_id),
        _ => None,
    };
    let picked = chosen
        .or_else(|| find_model(&models, &provider, &default_model))
        .or_else(|| {
            models
                .iter()
                .position(|(candidate_provider, _)| candidate_provider == &provider)
        });
    Ok(index_result(picked))
}

fn light_model(request: &Value) -> Result<Value, String> {
    let provider = required_string(request, "provider")?;
    let light_ids: Vec<String> = match request.get("lightIds") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let models = parse_models(request)?;
    let mut picked: Option<usize> = None;
    for id in &light_ids {
        picked = find_model(&models, &provider, id);
        if picked.is_some() {
            break;
        }
    }
    Ok(index_result(picked))
}

fn development_defaults_apply(request: &Value) -> Result<Value, String> {
    let development_defaults = required_bool(request, "developmentDefaults")?;
    let preference_provider = required_string(request, "preferenceProvider")?;
    let default_provider = required_string(request, "defaultProvider")?;
    let preference_model_null = required_bool(request, "preferenceModelNull")?;
    let applies = development_defaults && preference_provider == default_provider && preference_model_null;
    let mut result = Map::new();
    result.insert("applies".to_string(), Value::Bool(applies));
    Ok(Value::Object(result))
}

fn built_in_default(request: &Value) -> Result<Value, String> {
    let provider = required_string(request, "provider")?;
    let default_provider = required_string(request, "defaultProvider")?;
    let model = optional_string(request, "model")?;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(provider == default_provider && model.is_none()));
    Ok(Value::Object(result))
}

fn model_unavailable(request: &Value) -> Result<Value, String> {
    let provider_defined = required_bool(request, "providerDefined")?;
    let row_state = optional_string(request, "rowState")?;
    let listed = required_bool(request, "listed")?;
    let has_last_error = required_bool(request, "hasLastError")?;
    let code = if !provider_defined {
        "modelUnavailable"
    } else if row_state.as_deref() != Some("available") {
        "notReady"
    } else if listed {
        "notInList"
    } else if has_last_error {
        "listEmpty"
    } else {
        "listEmptyNoError"
    };
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn signed_index(request: &Value, field: &str) -> Result<i64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn creation_model(request: &Value) -> Result<Value, String> {
    let both_undefined = required_bool(request, "bothUndefined")?;
    let requested = required_bool(request, "requestedDefined")?;
    let found_index = signed_index(request, "foundIndex")?;
    let mismatch = required_bool(request, "providerMismatch")?;
    let default_index = signed_index(request, "defaultIndex")?;
    let first_index = signed_index(request, "firstProviderIndex")?;
    let (code, index) = if both_undefined {
        ("none", -1i64)
    } else if requested {
        if found_index < 0 {
            ("unavailable", -1)
        } else if mismatch {
            ("mismatch", found_index)
        } else {
            ("choice", found_index)
        }
    } else if default_index >= 0 {
        ("choice", default_index)
    } else if first_index >= 0 {
        ("choice", first_index)
    } else {
        ("noModel", -1)
    };
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code.to_string()));
    result.insert("index".to_string(), Value::from(index));
    Ok(Value::Object(result))
}

fn starting_choice_decision(request: &Value) -> Result<Value, String> {
    let development_index = signed_index(request, "developmentIndex")?;
    let development_start = required_bool(request, "developmentStart")?;
    let order = request
        .get("order")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let available = request
        .get("available")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let model_indexes = request
        .get("modelIndexes")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let number_at = |items: &[Value], position: usize| -> i64 {
        items.get(position).and_then(Value::as_i64).unwrap_or(-1)
    };
    let (code, position, index): (&str, i64, i64) = if development_index >= 0 {
        ("development", -1, development_index)
    } else {
        let mut found: Option<(i64, i64)> = None;
        for (slot, _) in order.iter().enumerate() {
            let chosen = slot == 0 && !development_start;
            let is_available = available.get(slot).and_then(Value::as_bool) == Some(true);
            if !chosen && !is_available {
                continue;
            }
            let model_index = number_at(model_indexes, slot);
            if model_index >= 0 {
                found = Some((slot as i64, model_index));
                break;
            }
        }
        match found {
            Some((slot, model_index)) => ("choice", slot, model_index),
            None => ("none", -1, -1),
        }
    };
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code.to_string()));
    result.insert("position".to_string(), Value::from(position));
    result.insert("index".to_string(), Value::from(index));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "startingModel" => starting_model(&request),
        "lightModel" => light_model(&request),
        "developmentDefaultsApply" => development_defaults_apply(&request),
        "builtInDefault" => built_in_default(&request),
        "modelUnavailable" => model_unavailable(&request),
        "creationModel" => creation_model(&request),
        "startingChoice" => starting_choice_decision(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_model_choice_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_model_choice_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
