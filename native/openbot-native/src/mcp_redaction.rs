use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const MASK: &str = "\u{2022}\u{2022}\u{2022}";
const USER_PROFILE_VARIABLES: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "PATH",
    "SHELL",
    "USERNAME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "SYSTEMROOT",
    "WINDIR",
];

fn is_config_literal(value: &str) -> bool {
    ["true", "false", "null", "none"]
        .iter()
        .any(|literal| value.eq_ignore_ascii_case(literal))
}

fn utf16_len(value: &str) -> usize {
    value.chars().map(char::len_utf16).sum()
}

const COMPONENT_SAFE: &str = "-_.!~*'()";
const PATH_SAFE: &str = "-_.!~*'()%/:@&=+$,;|[]\\";
const FRAGMENT_SAFE: &str = "-_.!~*'()%/:@&=+$,;|[]\\#?{}^";

fn percent_encoded(text: &str, safe: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii_alphanumeric() || safe.contains(character) {
            out.push(character);
            continue;
        }
        let mut buffer = [0u8; 4];
        for byte in character.encode_utf8(&mut buffer).bytes() {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn mask_values(text: &str, values: &[&str]) -> String {
    let mut result = text.to_string();
    for value in values {
        if utf16_len(value) < 4 || is_config_literal(value) {
            continue;
        }
        result = result.replace(value, MASK);
        for safe in [COMPONENT_SAFE, PATH_SAFE, FRAGMENT_SAFE] {
            let encoded = percent_encoded(value, safe);
            if encoded != *value {
                result = result.replace(&encoded, MASK);
            }
        }
    }
    result
}

fn extract_str_vec(value: &Value) -> Option<Vec<&str>> {
    let items = value.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str()?);
    }
    Some(out)
}

fn run_secret_values(request: &Value) -> Option<Value> {
    let entries = request.get("entries")?.as_array()?;
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else {
            continue;
        };
        for group in ["envValues", "headerValues", "urlValues"] {
            if let Some(items) = record.get(group).and_then(Value::as_array) {
                for item in items.iter().filter_map(Value::as_str) {
                    if utf16_len(item) >= 4 && !seen.iter().any(|known| known == item) {
                        seen.push(item.to_string());
                    }
                }
            }
        }
    }
    Some(json!({ "values": seen }))
}

fn run_longest_spaced(request: &Value) -> Option<Value> {
    let values = extract_str_vec(request.get("values")?)?;
    let mut longest: usize = 0;
    for value in values {
        if utf16_len(value) < 4 || is_config_literal(value) {
            continue;
        }
        if value
            .chars()
            .any(|character| character.is_whitespace() || character == '\u{feff}')
        {
            longest = longest.max(utf16_len(value));
        }
    }
    Some(json!({ "value": longest }))
}

fn run_is_inherited_profile(request: &Value) -> Option<Value> {
    let name = request.get("name")?.as_str()?;
    let value = request.get("value")?.as_str()?;
    let env_value = request.get("envValue").and_then(Value::as_str);
    let upper = name.to_ascii_uppercase();
    let matched = USER_PROFILE_VARIABLES.contains(&upper.as_str()) && env_value == Some(value);
    Some(json!({ "value": matched }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "maskValues" => {
            let text = request.get("text")?.as_str()?;
            let values = extract_str_vec(request.get("values")?)?;
            Some(json!({ "text": mask_values(text, &values) }))
        }
        "maskTexts" => {
            let texts = extract_str_vec(request.get("texts")?)?;
            let values = extract_str_vec(request.get("values")?)?;
            let masked: Vec<String> = texts
                .iter()
                .map(|text| mask_values(text, &values))
                .collect();
            Some(json!({ "values": masked }))
        }
        "secretValues" => run_secret_values(request),
        "longestSpacedValue" => run_longest_spaced(request),
        "isInheritedProfileValue" => run_is_inherited_profile(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_redaction_v1(input: *const c_char) -> *mut c_char {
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
    fn masks_secrets_while_ignoring_config_literals_and_short_values() {
        let res = handle(&json!({
            "op": "maskValues",
            "text": "DEBUG=true KEY=hunter22 PIN=abc UTF8=clave-ñ-99",
            "values": ["true", "null", "abc", "hunter22", "clave-ñ-99"],
        }))
        .expect("maskValues");
        assert_eq!(res["text"], "DEBUG=true KEY=••• PIN=abc UTF8=•••");
    }

    #[test]
    fn masks_batch_texts_preserving_order() {
        let res = handle(&json!({
            "op": "maskTexts",
            "texts": ["a secret-1", "b secret-2"],
            "values": ["secret-1", "secret-2"],
        }))
        .expect("maskTexts");
        assert_eq!(res["values"], json!(["a •••", "b •••"]));
    }

    #[test]
    fn deduplicates_secret_values_with_min_utf16_length() {
        let res = handle(&json!({
            "op": "secretValues",
            "entries": [
                {
                    "envValues": ["abc", "tok_1234", "tok_1234"],
                    "headerValues": ["hdr_5678"],
                    "urlValues": ["q=9999"],
                }
            ]
        }))
        .expect("secretValues");
        assert_eq!(res["values"], json!(["tok_1234", "hdr_5678", "q=9999"]));
    }

    #[test]
    fn computes_longest_spaced_value_and_inherited_profile() {
        let longest = handle(&json!({
            "op": "longestSpacedValue",
            "values": ["nospace-secret", "blue river quiet stone", "true"],
        }))
        .expect("longestSpacedValue");
        assert_eq!(longest["value"], 22);

        let inherited = handle(&json!({
            "op": "isInheritedProfileValue",
            "name": "home",
            "value": "/Users/test",
            "envValue": "/Users/test",
        }))
        .expect("isInheritedProfileValue");
        assert_eq!(inherited["value"], true);
    }
}
