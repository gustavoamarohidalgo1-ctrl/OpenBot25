use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const UNSUPPORTED_PROFILE_FIELDS: &str = "Remove unsupported profile fields.";

fn nullable_string(parent: &Value, name: &str) -> Option<Option<String>> {
    match parent.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    }
}

fn nullable_bool(parent: &Value, name: &str) -> Option<Option<bool>> {
    match parent.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Bool(value)) => Some(Some(*value)),
        Some(_) => None,
    }
}

fn nullable_count(parent: &Value, name: &str) -> Option<Option<i64>> {
    match parent.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Number(number)) => {
            let value = number.as_i64()?;
            if value >= 0 { Some(Some(value)) } else { None }
        }
        Some(_) => None,
    }
}

fn nullable_number(parent: &Value, name: &str) -> Option<Option<f64>> {
    match parent.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Number(number)) => {
            let value = number.as_f64()?;
            if value.is_finite() && (value == 0.0 || (1e-6..1e21).contains(&value.abs())) {
                Some(Some(value))
            } else {
                None
            }
        }
        Some(_) => None,
    }
}

fn format_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

fn format_path(raw: &Value) -> Option<String> {
    let items = raw.as_array()?;
    let mut parts: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) => parts.push(text.clone()),
            Value::Number(number) => parts.push(number.as_i64()?.to_string()),
            _ => return None,
        }
    }
    Some(parts.join("."))
}

fn string_array(parent: &Value, name: &str) -> Option<Vec<String>> {
    let items = parent.get(name)?.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str()?.to_string());
    }
    Some(out)
}

fn run_widens_settings(request: &Value) -> Option<Value> {
    let access = nullable_string(request, "access")?;
    let computer_use = nullable_bool(request, "computerUse")?;
    let enforced = request.get("enforced")?.as_bool()?;
    let computer_enabled = request.get("computerEnabled")?.as_bool()?;
    let widens = (access.as_deref() == Some("full") && enforced)
        || (computer_use == Some(true) && !computer_enabled);
    Some(json!({ "widens": widens }))
}

fn run_restriction_input(request: &Value) -> Option<Value> {
    let access = nullable_string(request, "access")?;
    let computer_use = nullable_bool(request, "computerUse")?;
    let access_value = if access.as_deref() == Some("workspace") {
        Value::String("workspace".to_string())
    } else {
        Value::Null
    };
    let computer_value = if computer_use == Some(false) {
        Value::Bool(false)
    } else {
        Value::Null
    };
    Some(json!({ "access": access_value, "computerUse": computer_value }))
}

fn run_error_message(request: &Value) -> Option<Value> {
    let raw = request.get("issues")?.as_array()?;
    let mut details: Vec<String> = Vec::with_capacity(raw.len());
    for issue in raw {
        let code = issue.get("code")?.as_str()?;
        if code == "unrecognized_keys" {
            let unsupported = nullable_string(issue, "unsupportedText")?;
            details.push(unsupported.unwrap_or_else(|| UNSUPPORTED_PROFILE_FIELDS.to_string()));
            continue;
        }
        let joined = format_path(issue.get("path")?)?;
        let field = if joined.is_empty() { "arguments" } else { joined.as_str() };
        let origin = nullable_string(issue, "origin")?;
        let input_length = nullable_count(issue, "inputLength")?;
        if code == "too_big"
            && origin.as_deref() == Some("string")
            && let Some(length) = input_length
        {
            let maximum = nullable_number(issue, "maximum")??;
            details.push(format!(
                "{field} must have at most {} characters; received {length}. Shorten it and retry.",
                format_number(maximum),
            ));
            continue;
        }
        let message = issue.get("message")?.as_str()?;
        details.push(format!("{field}: {message}"));
    }
    Some(json!({ "text": format!("{} Correct the arguments and retry.", details.join(" ")) }))
}

fn run_channel_unsupported_text(request: &Value) -> Option<Value> {
    let tool = request.get("tool")?.as_str()?;
    let raw_path = request.get("path")?;
    let joined = format_path(raw_path)?;
    let path_items = raw_path.as_array()?;
    let create_fields = string_array(request, "createFields")?;
    let update_fields = string_array(request, "updateFields")?;
    let icon_fields = string_array(request, "iconFields")?;
    let text = if path_items.is_empty() {
        let fields = if tool == "create_channel" {
            &create_fields
        } else {
            &update_fields
        };
        format!(
            "Remove the fields that {tool} does not take. It takes: {}.",
            fields.join(", ")
        )
    } else if path_items.len() == 1 && path_items[0].as_str() == Some("icon") {
        format!(
            "Remove the fields that icon does not take. It takes: {}.",
            icon_fields.join(", ")
        )
    } else {
        format!("Remove the fields that {joined} does not take.")
    };
    Some(json!({ "text": text }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "widensSettings" => run_widens_settings(request),
        "restrictionInput" => run_restriction_input(request),
        "errorMessage" => run_error_message(request),
        "channelUnsupportedText" => run_channel_unsupported_text(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_profile_tools_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_widens_settings_and_restriction_input() {
        assert_eq!(
            handle(&json!({
                "op": "widensSettings",
                "access": "full",
                "computerUse": null,
                "enforced": true,
                "computerEnabled": true
            }))
            .unwrap(),
            json!({ "widens": true })
        );
        assert_eq!(
            handle(&json!({
                "op": "restrictionInput",
                "access": "workspace",
                "computerUse": false
            }))
            .unwrap(),
            json!({ "access": "workspace", "computerUse": false })
        );
    }

    #[test]
    fn formats_profile_error_message_with_utf8_and_too_big() {
        let response = handle(&json!({
            "op": "errorMessage",
            "issues": [
                {
                    "code": "too_big",
                    "path": ["bio"],
                    "message": "too long",
                    "origin": "string",
                    "maximum": 100,
                    "inputLength": 140,
                    "unsupportedText": null
                },
                {
                    "code": "custom",
                    "path": ["nombre"],
                    "message": "inválido en español",
                    "origin": null,
                    "maximum": null,
                    "inputLength": null,
                    "unsupportedText": null
                }
            ]
        }))
        .unwrap();
        let text = response["text"].as_str().unwrap();
        assert!(text.contains("bio must have at most 100 characters; received 140."));
        assert!(text.contains("nombre: inválido en español"));
    }

    #[test]
    fn formats_channel_unsupported_text_for_root_and_icon() {
        let root = handle(&json!({
            "op": "channelUnsupportedText",
            "tool": "create_channel",
            "path": [],
            "createFields": ["name", "icon"],
            "updateFields": ["name"],
            "iconFields": ["emoji", "color"]
        }))
        .unwrap();
        assert_eq!(
            root["text"],
            "Remove the fields that create_channel does not take. It takes: name, icon."
        );
    }
}
