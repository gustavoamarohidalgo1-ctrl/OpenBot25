use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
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
        Some(Value::String(text)) => Ok(Option::Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn cline_tier_model(request: &Value) -> Result<Value, String> {
    let id = required_string(request, "id")?;
    let given_name = optional_string(request, "name")?;
    let description = optional_string(request, "description")?;
    let tier = required_string(request, "tier")?;
    let provider = required_string(request, "provider")?;
    let trimmed_given = given_name.map(|name| js_trim(&name).to_string());
    let base_name = match &trimmed_given {
        Some(name) if !name.is_empty() && name != &id => name.clone(),
        _ => match id.find('/') {
            Some(position) => id[position + 1..].to_string(),
            None => id.clone(),
        },
    };
    let suffix = format!("({})", tier.to_lowercase());
    let name = if base_name.to_lowercase().ends_with(&suffix) {
        base_name
    } else {
        format!("{base_name} ({tier})")
    };
    let mut config = Map::new();
    config.insert("provider".to_string(), Value::String(provider));
    let mut unlisted = Map::new();
    unlisted.insert("config".to_string(), Value::Object(config));
    let mut result = Map::new();
    result.insert("id".to_string(), Value::String(id));
    result.insert("name".to_string(), Value::String(name));
    result.insert(
        "description".to_string(),
        Value::String(
            description
                .map(|text| js_trim(&text).to_string())
                .unwrap_or_default(),
        ),
    );
    result.insert(
        "defaultReasoningEffort".to_string(),
        Value::String("medium".to_string()),
    );
    result.insert(
        "supportedReasoningEfforts".to_string(),
        Value::Array(vec![Value::String("medium".to_string())]),
    );
    result.insert("reasoningEffortConfigurable".to_string(), Value::Bool(false));
    result.insert("usesModelReasoningEffort".to_string(), Value::Null);
    result.insert("unlisted".to_string(), Value::Object(unlisted));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "clineTierModel" => cline_tier_model(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_cline_models_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_cline_models_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
