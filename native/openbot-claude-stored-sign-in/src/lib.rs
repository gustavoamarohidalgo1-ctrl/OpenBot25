use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn text_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    let stored = match value {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("value".to_string(), stored);
    Ok(Value::Object(result))
}

const OVERRIDE_NAMES: [&str; 21] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_IDENTITY_TOKEN",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_HOST_CREDS_FILE",
    "CLAUDE_CODE_HOST_AUTH_ENV_VAR",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CLAUDE_CODE_FORCE_WINDOWS_CREDMAN",
    "USE_STAGING_OAUTH",
    "USE_LOCAL_OAUTH",
    "CLAUDE_CODE_CUSTOM_OAUTH_URL",
];

fn entries_of(value: &Value) -> Result<&Vec<Value>, String> {
    value
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn pair_of(pair: &Value) -> Result<(&str, &Value), String> {
    let Some(items) = pair.as_array() else {
        return Err("invalidRequest".to_string());
    };
    if items.len() != 2 {
        return Err("invalidRequest".to_string());
    }
    let Some(key) = items[0].as_str() else {
        return Err("invalidRequest".to_string());
    };
    Ok((key, &items[1]))
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map(|text| text != 0.0).unwrap_or(false),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn has_auth_override(entries: &[Value]) -> Result<bool, String> {
    for pair in entries {
        let (key, value) = pair_of(pair)?;
        if OVERRIDE_NAMES.contains(&key) && js_truthy(value) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn keychain_account(user: Option<&str>, username: Option<&str>) -> String {
    let raw = match user {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => username.map(|value| value.to_string()).unwrap_or_else(|| "claude-code-user".to_string()),
    };
    let valid = !raw.is_empty()
        && raw
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || value == '.' || value == '_' || value == '-');
    if valid {
        raw
    } else {
        "claude-code-user".to_string()
    }
}

fn credential_parts(texts: &[Value], expected: i64) -> Option<String> {
    let mut joined = String::new();
    for text in texts {
        let part = text.as_str()?;
        joined.push_str(part);
    }
    if joined.encode_utf16().count() as i64 == expected {
        Some(joined)
    } else {
        None
    }
}

fn settings_has_sign_in(helper: Option<&str>, entries: &[Value]) -> Result<bool, String> {
    let has_helper = helper.map(|value| !value.is_empty()).unwrap_or(false);
    Ok(has_helper || has_auth_override(entries)?)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "keychainAccount" => {
            let user = request.get("user").and_then(Value::as_str);
            let username = request.get("username").and_then(Value::as_str);
            string_result(keychain_account(user, username))
        }
        "hasAuthOverride" => bool_result(has_auth_override(entries_of(&request)?)?),
        "credentialParts" => {
            let texts = request
                .get("texts")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let expected = request
                .get("expectedLength")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            text_result(credential_parts(texts, expected))
        }
        "settingsHasSignIn" => {
            let helper = field_str(&request, "apiKeyHelper");
            bool_result(settings_has_sign_in(helper, entries_of(&request)?)?)
        }
        "parseStoredSettings" => {
            let text = request.get("text").and_then(Value::as_str);
            let value = match text {
                Some(raw) => settings_account(raw),
                None => settings_value(false, Value::Null, Value::Null, Value::Null, false),
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value);
            Ok(Value::Object(result))
        }
        "credentialManagerTarget" => {
            let service = field_str(&request, "service").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(format!("{service}/claude-code-user"))
        }
        "keychainServiceName" => {
            let suffix = request.get("suffix").and_then(Value::as_str).unwrap_or("");
            string_result(format!("Claude Code-credentials{suffix}"))
        }
        "settingsTextChoice" => {
            let legacy = request.get("legacy").and_then(Value::as_str);
            let fallback = request.get("fallback").and_then(Value::as_str);
            let chosen = match legacy.filter(|text| !text.is_empty()) {
                Some(text) => Some(text.to_string()),
                None => fallback.map(|text| text.to_string()),
            };
            text_result(chosen)
        }
        "customConfigSuffix" => {
            let custom = request.get("custom").and_then(Value::as_bool).unwrap_or(false);
            let hash = request.get("hash8").and_then(Value::as_str);
            let suffix = match (custom, hash) {
                (true, Some(text)) => format!("-{text}"),
                _ => String::new(),
            };
            string_result(suffix)
        }
        "credentialPartCountValid" => {
            let count = request
                .get("count")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result((1..=256).contains(&count))
        }
        "hasCustomConfigDir" => {
            let entries = entries_of(&request)?;
            let mut found = false;
            for pair in entries {
                let (key, value) = pair_of(pair)?;
                if key == "CLAUDE_CONFIG_DIR" && js_truthy(value) {
                    found = true;
                    break;
                }
            }
            bool_result(found)
        }
        "isCredentialManagerFlag" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(value.as_bool() == Some(true))
        }
        "settingsBasePath" => {
            let custom = request.get("customDir").and_then(Value::as_str);
            let home = field_str(&request, "homeDir").ok_or_else(|| "invalidRequest".to_string())?;
            let chosen = match custom {
                Some(text) if !text.is_empty() => text.to_string(),
                _ => home.to_string(),
            };
            string_result(chosen)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_claude_stored_sign_in_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_claude_stored_sign_in_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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

fn settings_value(has: bool, email: Value, org_id: Value, org_name: Value, credential: bool) -> Value {
    let mut out = Map::new();
    out.insert("hasAccount".to_string(), Value::Bool(has));
    out.insert("email".to_string(), email);
    out.insert("orgId".to_string(), org_id);
    out.insert("orgName".to_string(), org_name);
    out.insert("credentialManager".to_string(), Value::Bool(credential));
    Value::Object(out)
}

fn settings_field(account: &Map<String, Value>, key: &str) -> Option<Value> {
    match account.get(key) {
        None | Some(Value::Null) => Some(Value::Null),
        Some(Value::String(text)) => Some(Value::String(text.clone())),
        Some(_) => None,
    }
}

fn settings_account(text: &str) -> Value {
    let parsed: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => return settings_value(false, Value::Null, Value::Null, Value::Null, false),
    };
    let credential = parsed
        .get("cachedGrowthBookFeatures")
        .and_then(Value::as_object)
        .and_then(|flags| flags.get("tengu_windows_credman"))
        .map(|value| value.as_bool() == Some(true))
        .unwrap_or(false);
    let Some(account) = parsed.get("oauthAccount").filter(|value| !value.is_null()) else {
        return settings_value(false, Value::Null, Value::Null, Value::Null, credential);
    };
    let Some(map) = account.as_object() else {
        return settings_value(false, Value::Null, Value::Null, Value::Null, credential);
    };
    let (email, org_id, org_name) = match (
        settings_field(map, "emailAddress"),
        settings_field(map, "organizationUuid"),
        settings_field(map, "organizationName"),
    ) {
        (Some(email), Some(org_id), Some(org_name)) => (email, org_id, org_name),
        _ => return settings_value(false, Value::Null, Value::Null, Value::Null, credential),
    };
    settings_value(true, email, org_id, org_name, credential)
}
