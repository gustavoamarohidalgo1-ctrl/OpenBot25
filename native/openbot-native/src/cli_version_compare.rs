use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
    let is_lower_hex = |text: &str| {
        (7..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    let is_two_digits = |text: &str| text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit());
    match parts.as_slice() {
        [first, second, third, hash] => {
            is_two_digits(first) && is_two_digits(second) && is_two_digits(third) && is_lower_hex(hash)
        }
        [hash] => is_lower_hex(hash),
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
            return if left_trim.len() < right_trim.len() {
                -1.0
            } else {
                1.0
            };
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

struct InstalledChoiceInput<'a> {
    resolved_source: &'a str,
    resolved_version: &'a str,
    installed_source: Option<&'a str>,
    installed_version: Option<&'a str>,
    installed_incomplete: bool,
    prefer_installed: bool,
    installed_chosen: bool,
}

fn choose_installed(input: InstalledChoiceInput<'_>) -> Value {
    let mut out = Map::new();
    let mut resolved = || {
        out.insert("choice".to_string(), Value::String("resolved".to_string()));
        out.insert("passedSource".to_string(), Value::Null);
        out.insert("passedVersion".to_string(), Value::Null);
        out.insert("passedIncomplete".to_string(), Value::Bool(false));
        Value::Object(out.clone())
    };
    if input.resolved_source != "managed" || input.installed_source != Some("system") {
        return resolved();
    }
    let installed_version = input.installed_version.unwrap_or("");
    let as_new = installed_version == input.resolved_version
        || older_version(input.resolved_version, installed_version);
    if input.prefer_installed && (input.installed_chosen || (as_new && !input.installed_incomplete)) {
        let copy_offered = input.installed_incomplete || older_version(installed_version, input.resolved_version);
        out.insert("choice".to_string(), Value::String("installed".to_string()));
        if copy_offered {
            out.insert("passedSource".to_string(), Value::String("managed".to_string()));
            out.insert(
                "passedVersion".to_string(),
                Value::String(input.resolved_version.to_string()),
            );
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
    out.insert(
        "passedIncomplete".to_string(),
        Value::Bool(input.installed_incomplete),
    );
    Value::Object(out)
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "compareReleases" => {
            let left = record.get("left")?.as_str()?;
            let right = record.get("right")?.as_str()?;
            result.insert("value".to_string(), Value::from(compare_releases(left, right)));
        }
        "isVersion" => {
            let value = record.get("value")?.as_str()?;
            result.insert("value".to_string(), Value::Bool(is_version(value)));
        }
        "olderVersion" => {
            let installed = record.get("installed")?.as_str()?;
            let target = record.get("target")?.as_str()?;
            result.insert("value".to_string(), Value::Bool(older_version(installed, target)));
        }
        "chooseInstalled" => {
            let input = InstalledChoiceInput {
                resolved_source: record.get("resolvedSource")?.as_str()?,
                resolved_version: record.get("resolvedVersion")?.as_str()?,
                installed_source: record.get("installedSource").and_then(Value::as_str),
                installed_version: record.get("installedVersion").and_then(Value::as_str),
                installed_incomplete: record
                    .get("installedIncomplete")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                prefer_installed: record
                    .get("preferInstalled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                installed_chosen: record
                    .get("installedChosen")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            result.insert("value".to_string(), choose_installed(input));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_cli_version_compare_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_and_chooses_installed() {
        assert_eq!(compare_releases("1.2.10", "1.2.2"), 1.0);
        assert!(is_version("2.1.0-26-12-13-abcdef1"));
        assert!(is_version("2.1.0-abcdef1"));
        assert!(!is_version("2.1.0-ABCDEF1"));
        assert!(older_version("1.0.0", "1.0.1"));

        let choice = dispatch(&serde_json::json!({
            "op": "chooseInstalled",
            "resolvedSource": "managed",
            "resolvedVersion": "1.2.0",
            "installedSource": "system",
            "installedVersion": "1.3.0",
            "installedIncomplete": false,
            "preferInstalled": true,
            "installedChosen": false
        }))
        .unwrap();
        assert_eq!(choice["value"]["choice"], "installed");
    }
}
