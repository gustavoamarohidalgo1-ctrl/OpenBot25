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

fn number_result(value: f64) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(value));
    Ok(Value::Object(result))
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn is_version(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0;
    let mut groups = 0;
    while groups < 3 {
        let start = index;
        while index < chars.len() && chars[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
        groups += 1;
        if groups < 3 {
            if index >= chars.len() || chars[index] != '.' {
                return false;
            }
            index += 1;
        }
    }
    if index == chars.len() {
        return true;
    }
    if chars[index] != '-' {
        return false;
    }
    let rest: String = chars[index + 1..].iter().collect();
    let parts: Vec<&str> = rest.split('-').collect();
    let is_hex = |text: &str| !text.is_empty() && text.chars().all(|value| value.is_ascii_hexdigit());
    match parts.as_slice() {
        [date, hash] => {
            date.len() == 10
                && date.chars().enumerate().all(|(position, value)| {
                    if position == 4 || position == 7 {
                        value == '-'
                    } else {
                        value.is_ascii_digit()
                    }
                })
                && (7..=40).contains(&hash.len())
                && is_hex(hash)
        }
        [hash] => (7..=40).contains(&hash.len()) && is_hex(hash),
        _ => false,
    }
}

fn release_key(version: &str) -> String {
    let trimmed = match version.rfind('-') {
        Some(index) => {
            let suffix = &version[index + 1..];
            let hex_len = suffix.chars().take_while(|value| value.is_ascii_hexdigit()).count();
            if hex_len == suffix.len() && (7..=40).contains(&hex_len) {
                &version[..index]
            } else {
                version
            }
        }
        None => version,
    };
    trimmed.replace('-', ".")
}

fn compare_segment(left: &str, right: &str) -> f64 {
    let left_digits = !left.is_empty() && left.chars().all(|value| value.is_ascii_digit());
    let right_digits = !right.is_empty() && right.chars().all(|value| value.is_ascii_digit());
    if left_digits && right_digits {
        let left_trim = left.trim_start_matches('0');
        let right_trim = right.trim_start_matches('0');
        if left_trim.len() != right_trim.len() {
            return if left_trim.len() < right_trim.len() { -1.0 } else { 1.0 };
        }
        if left_trim != right_trim {
            return if left_trim < right_trim { -1.0 } else { 1.0 };
        }
        return 0.0;
    }
    if left == right {
        0.0
    } else if left < right {
        -1.0
    } else {
        1.0
    }
}

fn compare_releases(left: &str, right: &str) -> f64 {
    let left_key = release_key(left);
    let right_key = release_key(right);
    let left_parts: Vec<&str> = left_key.split('.').collect();
    let right_parts: Vec<&str> = right_key.split('.').collect();
    let count = left_parts.len().max(right_parts.len());
    for index in 0..count {
        let left_part = left_parts.get(index).copied().unwrap_or("");
        let right_part = right_parts.get(index).copied().unwrap_or("");
        let compared = compare_segment(left_part, right_part);
        if compared != 0.0 {
            return compared;
        }
    }
    0.0
}

fn older_version(installed: &str, target: &str) -> bool {
    is_version(installed) && is_version(target) && compare_releases(installed, target) < 0.0
}

fn choose_installed(
    resolved_source: &str,
    resolved_version: &str,
    installed_source: Option<&str>,
    installed_version: Option<&str>,
    installed_incomplete: bool,
    prefer_installed: bool,
    installed_chosen: bool,
) -> Value {
    let mut out = Map::new();
    let mut resolved = || {
        out.insert("choice".to_string(), Value::String("resolved".to_string()));
        out.insert("passedSource".to_string(), Value::Null);
        out.insert("passedVersion".to_string(), Value::Null);
        out.insert("passedIncomplete".to_string(), Value::Bool(false));
        Value::Object(out.clone())
    };
    if resolved_source != "managed" || installed_source != Some("system") {
        return resolved();
    }
    let installed_version = installed_version.unwrap_or("");
    let as_new = installed_version == resolved_version || older_version(resolved_version, installed_version);
    if prefer_installed && (installed_chosen || (as_new && !installed_incomplete)) {
        let copy_offered = installed_incomplete || older_version(installed_version, resolved_version);
        out.insert("choice".to_string(), Value::String("installed".to_string()));
        if copy_offered {
            out.insert("passedSource".to_string(), Value::String("managed".to_string()));
            out.insert("passedVersion".to_string(), Value::String(resolved_version.to_string()));
        } else {
            out.insert("passedSource".to_string(), Value::Null);
            out.insert("passedVersion".to_string(), Value::Null);
        }
        out.insert("passedIncomplete".to_string(), Value::Bool(false));
        return Value::Object(out);
    }
    out.insert("choice".to_string(), Value::String("resolved".to_string()));
    out.insert("passedSource".to_string(), Value::String("system".to_string()));
    out.insert("passedVersion".to_string(), Value::String(installed_version.to_string()));
    out.insert("passedIncomplete".to_string(), Value::Bool(installed_incomplete));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "compareReleases" => {
            let left = field_str(&request, "left").ok_or_else(|| "invalidRequest".to_string())?;
            let right = field_str(&request, "right").ok_or_else(|| "invalidRequest".to_string())?;
            number_result(compare_releases(left, right))
        }
        "isVersion" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_version(value))
        }
        "olderVersion" => {
            let installed = field_str(&request, "installed").ok_or_else(|| "invalidRequest".to_string())?;
            let target = field_str(&request, "target").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(older_version(installed, target))
        }
        "chooseInstalled" => {
            let resolved_source =
                field_str(&request, "resolvedSource").ok_or_else(|| "invalidRequest".to_string())?;
            let resolved_version =
                field_str(&request, "resolvedVersion").ok_or_else(|| "invalidRequest".to_string())?;
            let installed_source = request.get("installedSource").and_then(Value::as_str);
            let installed_version = request.get("installedVersion").and_then(Value::as_str);
            let installed_incomplete = request
                .get("installedIncomplete")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let prefer = request.get("preferInstalled").and_then(Value::as_bool).unwrap_or(false);
            let chosen = request.get("installedChosen").and_then(Value::as_bool).unwrap_or(false);
            value_result(choose_installed(
                resolved_source,
                resolved_version,
                installed_source,
                installed_version,
                installed_incomplete,
                prefer,
                chosen,
            ))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_cli_version_compare_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_cli_version_compare_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
