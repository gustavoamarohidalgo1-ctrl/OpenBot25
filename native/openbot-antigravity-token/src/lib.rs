use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const GOOGLE_SIGN_IN: &str = "oauth-personal";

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

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn refresh_token(request: &Value) -> Result<Value, String> {
    let method = nullable_string_field(request, "method")?;
    let token = nullable_string_field(request, "refreshToken")?;
    let selected = match (method.as_deref(), token.as_deref()) {
        (Some(value), _) if value != GOOGLE_SIGN_IN => None,
        (_, Some(value)) if !value.is_empty() => Some(value.to_string()),
        _ => None,
    };
    let mut result = Map::new();
    result.insert(
        "refreshToken".to_string(),
        selected.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn email_text(request: &Value) -> Result<Value, String> {
    let email = nullable_string_field(request, "email")?;
    let trimmed = email.as_deref().map(|text| text.trim_matches(is_js_space)).unwrap_or("");
    let selected = if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    };
    let mut result = Map::new();
    result.insert(
        "email".to_string(),
        selected.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn token_file_text(request: &Value) -> Result<Value, String> {
    let refresh_token = string_field(request, "refreshToken")?;
    let mut token = Map::new();
    token.insert("access_token".to_string(), Value::String(String::new()));
    token.insert("token_type".to_string(), Value::String("Bearer".to_string()));
    token.insert("refresh_token".to_string(), Value::String(refresh_token));
    token.insert(
        "expiry".to_string(),
        Value::String("2000-01-01T00:00:00Z".to_string()),
    );
    let mut outer = Map::new();
    outer.insert("token".to_string(), Value::Object(token));
    outer.insert("auth_method".to_string(), Value::String("consumer".to_string()));
    outer.insert("id_token_email".to_string(), Value::String(String::new()));
    let text = serde_json::to_string(&Value::Object(outer)).map_err(|_| invalid())?;
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "refreshToken" => refresh_token(&request),
        "emailText" => email_text(&request),
        "tokenFileText" => token_file_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_antigravity_token_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_antigravity_token_next(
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
