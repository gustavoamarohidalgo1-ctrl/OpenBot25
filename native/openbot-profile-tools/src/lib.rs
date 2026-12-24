use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const UNSUPPORTED_PROFILE_FIELDS: &str = "Remove unsupported profile fields.";

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn nullable_bool_field(parent: &Value, name: &str) -> Result<Option<bool>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(invalid()),
    }
}

fn nullable_count_field(parent: &Value, name: &str) -> Result<Option<i64>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => {
            let value = number.as_i64().ok_or_else(invalid)?;
            if value >= 0 {
                Ok(Some(value))
            } else {
                Err(invalid())
            }
        }
        Some(_) => Err(invalid()),
    }
}

fn nullable_number_field(parent: &Value, name: &str) -> Result<Option<f64>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                let magnitude = value.abs();
                if value == 0.0 || (1e-6..1e21).contains(&magnitude) {
                    Ok(Some(value))
                } else {
                    Err(invalid())
                }
            } else {
                Err(invalid())
            }
        }
        Some(_) => Err(invalid()),
    }
}

fn format_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    format!("{value}")
}

fn widens_settings(request: &Value) -> Result<Value, String> {
    let access = nullable_string_field(request, "access")?;
    let computer_use = nullable_bool_field(request, "computerUse")?;
    let enforced = bool_field(request, "enforced")?;
    let computer_enabled = bool_field(request, "computerEnabled")?;
    let widens = (access.as_deref() == Some("full") && enforced)
        || (computer_use == Some(true) && !computer_enabled);
    let mut result = Map::new();
    result.insert("widens".to_string(), Value::Bool(widens));
    Ok(Value::Object(result))
}

fn restriction_input(request: &Value) -> Result<Value, String> {
    let access = nullable_string_field(request, "access")?;
    let computer_use = nullable_bool_field(request, "computerUse")?;
    let mut result = Map::new();
    let access_value = if access.as_deref() == Some("workspace") {
        Value::String("workspace".to_string())
    } else {
        Value::Null
    };
    result.insert("access".to_string(), access_value);
    let computer_value = if computer_use == Some(false) {
        Value::Bool(false)
    } else {
        Value::Null
    };
    result.insert("computerUse".to_string(), computer_value);
    Ok(Value::Object(result))
}

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn safe_integer(number: &serde_json::Number) -> Option<i64> {
    let value = number.as_f64()?;
    if !value.is_finite() || value.fract() != 0.0 || value.abs() > MAX_SAFE_INTEGER {
        return None;
    }
    Some(value as i64)
}

fn format_path(raw: &Value) -> Result<String, String> {
    let items = match raw {
        Value::Array(items) => items,
        _ => return Err(invalid()),
    };
    let mut parts: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) => parts.push(text.clone()),
            Value::Number(number) => {
                let value = safe_integer(number).ok_or_else(invalid)?;
                parts.push(value.to_string());
            }
            _ => return Err(invalid()),
        }
    }
    Ok(parts.join("."))
}

fn error_message(request: &Value) -> Result<Value, String> {
    let raw = match request.get("issues") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut details: Vec<String> = Vec::with_capacity(raw.len());
    for issue in raw {
        let code = string_field(issue, "code")?;
        if code == "unrecognized_keys" {
            let unsupported = nullable_string_field(issue, "unsupportedText")?;
            details.push(unsupported.unwrap_or_else(|| UNSUPPORTED_PROFILE_FIELDS.to_string()));
            continue;
        }
        let raw_path = issue.get("path").ok_or_else(invalid)?;
        let joined = format_path(raw_path)?;
        let field = if joined.is_empty() { "arguments" } else { joined.as_str() };
        let origin = nullable_string_field(issue, "origin")?;
        let input_length = nullable_count_field(issue, "inputLength")?;
        if code == "too_big" && origin.as_deref() == Some("string") && input_length.is_some() {
            let maximum = nullable_number_field(issue, "maximum")?.ok_or_else(invalid)?;
            details.push(format!(
                "{field} must have at most {} characters; received {}. Shorten it and retry.",
                format_number(maximum),
                input_length.unwrap_or(0)
            ));
            continue;
        }
        let message = string_field(issue, "message")?;
        details.push(format!("{field}: {message}"));
    }
    let text = format!("{} Correct the arguments and retry.", details.join(" "));
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn error_message_from_issues(request: &Value) -> Result<Value, String> {
    let raw = match request.get("issues") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut prepared: Vec<Value> = Vec::with_capacity(raw.len());
    for issue in raw {
        let record = issue.as_object().ok_or_else(invalid)?;
        let code = string_field(issue, "code")?;
        let message = string_field(issue, "message")?;
        let path = record.get("path").ok_or_else(invalid)?;
        let parts = path.as_array().ok_or_else(invalid)?;
        for part in parts {
            match part {
                Value::String(_) => {}
                Value::Number(number) => {
                    safe_integer(number).ok_or_else(invalid)?;
                }
                _ => return Err(invalid()),
            }
        }
        if let Some(origin) = record.get("origin")
            && origin != &Value::Null
            && !origin.is_string()
        {
            return Err(invalid());
        }
        if let Some(maximum) = record.get("maximum")
            && maximum != &Value::Null
        {
            let number = maximum.as_f64().ok_or_else(invalid)?;
            if !number.is_finite() {
                return Err(invalid());
            }
        }
        if let Some(unsupported) = record.get("unsupportedText")
            && unsupported != &Value::Null
            && !unsupported.is_string()
        {
            return Err(invalid());
        }
        let input_length = match record.get("input") {
            Some(Value::String(text)) => Some(text.encode_utf16().count()),
            _ => None,
        };
        if code == "too_big"
            && record.get("origin").and_then(Value::as_str) == Some("string")
            && input_length.is_some()
            && !matches!(record.get("maximum"), Some(Value::Number(_)))
        {
            return Err(invalid());
        }
        let mut item = Map::new();
        item.insert("code".to_string(), Value::String(code));
        item.insert("path".to_string(), path.clone());
        item.insert("message".to_string(), Value::String(message));
        item.insert(
            "origin".to_string(),
            record.get("origin").cloned().unwrap_or(Value::Null),
        );
        item.insert(
            "maximum".to_string(),
            match record.get("maximum") {
                Some(Value::Number(number)) => Value::Number(number.clone()),
                _ => Value::Null,
            },
        );
        item.insert(
            "inputLength".to_string(),
            input_length.map_or(Value::Null, |length| Value::from(length as u64)),
        );
        item.insert(
            "unsupportedText".to_string(),
            record.get("unsupportedText").cloned().unwrap_or(Value::Null),
        );
        prepared.push(Value::Object(item));
    }
    let mut inner = Map::new();
    inner.insert("issues".to_string(), Value::Array(prepared));
    error_message(&Value::Object(inner))
}

fn string_array_field(parent: &Value, name: &str) -> Result<Vec<String>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn channel_unsupported_text(request: &Value) -> Result<Value, String> {
    let tool = string_field(request, "tool")?;
    let raw_path = request.get("path").ok_or_else(invalid)?;
    let joined = format_path(raw_path)?;
    let path_items = match raw_path {
        Value::Array(items) => items,
        _ => return Err(invalid()),
    };
    let create_fields = string_array_field(request, "createFields")?;
    let update_fields = string_array_field(request, "updateFields")?;
    let icon_fields = string_array_field(request, "iconFields")?;
    let text = if path_items.is_empty() {
        let fields = if tool == "create_channel" { &create_fields } else { &update_fields };
        format!("Remove the fields that {tool} does not take. It takes: {}.", fields.join(", "))
    } else if path_items.len() == 1 && path_items[0].as_str() == Some("icon") {
        format!("Remove the fields that icon does not take. It takes: {}.", icon_fields.join(", "))
    } else {
        format!("Remove the fields that {joined} does not take.")
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn profile_unsupported_text(request: &Value) -> Result<Value, String> {
    let tool = string_field(request, "tool")?;
    let path_items = match request.get("path") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let tool_fields = request.get("toolFields").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()
    });
    let backup_models_fields = string_field(request, "backupModelsFields")?;
    let backup_model_fields = string_field(request, "backupModelFields")?;
    let first = path_items.first().and_then(Value::as_str);
    let text = if path_items.is_empty() {
        match &tool_fields {
            Some(fields) => format!(
                "Remove unsupported profile fields. {tool} takes only: {}.",
                fields.join(", ")
            ),
            None => "Remove unsupported profile fields.".to_string(),
        }
    } else if tool != "update_profile" || first != Some("backupModels") {
        "Remove unsupported profile fields.".to_string()
    } else if path_items.len() == 1 {
        format!(
            "Remove unsupported profile fields. backupModels takes only: {backup_models_fields}. Each backupModels.order entry takes only: {backup_model_fields}."
        )
    } else if path_items.len() == 3
        && path_items[1].as_str() == Some("order")
        && path_items[2].is_number()
    {
        format!(
            "Remove unsupported profile fields. Each backupModels.order entry takes only: {backup_model_fields}."
        )
    } else {
        "Remove unsupported profile fields.".to_string()
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "widensSettings" => widens_settings(&request),
        "restrictionInput" => restriction_input(&request),
        "errorMessage" => error_message(&request),
        "errorMessageFromIssues" => error_message_from_issues(&request),
        "channelUnsupportedText" => channel_unsupported_text(&request),
        "profileUnsupportedText" => profile_unsupported_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_profile_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_profile_tools_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
