use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn join_normalized(root: &str, name: &str, separator: &str) -> String {
    let windows = separator == "\\";
    let split_kind = |text: &str| -> Vec<String> {
        if windows {
            text.split(['/', '\\']).map(str::to_string).collect()
        } else {
            text.split('/').map(str::to_string).collect()
        }
    };
    let is_absolute = root.starts_with(separator)
        || (windows && root.starts_with('/'));
    let unc = windows
        && root.chars().take(2).filter(|ch| *ch == '/' || *ch == '\\').count() == 2
        && root.len() >= 2;
    let mut segments = split_kind(root);
    segments.extend(split_kind(name));
    let mut out: Vec<String> = Vec::new();
    let mut reserved = 0usize;
    let mut skip = 0usize;
    if unc {
        let mut taken = 0;
        for segment in &segments {
            if taken == 2 {
                break;
            }
            if !segment.is_empty() {
                out.push(segment.clone());
                taken += 1;
                skip += 1;
            }
        }
        reserved = out.len();
    } else if windows && let Some(first) = segments.first() {
        let first_bytes = first.as_bytes();
        if first_bytes.len() == 2 && first_bytes[0].is_ascii_alphabetic() && first_bytes[1] == b':' {
            out.push(first.clone());
            reserved = 1;
            skip = 1;
        }
    }
    for segment in segments.iter().skip(skip) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if out.len() > reserved && out.last().is_some_and(|last| last != "..") {
                out.pop();
            } else if !is_absolute {
                out.push(segment.clone());
            }
            continue;
        }
        out.push(segment.clone());
    }
    let joined = out.join(separator);
    if unc {
        format!("{separator}{separator}{joined}")
    } else if is_absolute {
        format!("{separator}{joined}")
    } else {
        joined
    }
}

fn is_home_skill_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug != "."
        && slug != ".."
        && !slug.bytes().any(|byte| byte == b'/' || byte == b'\\' || byte == 0)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "root" => {
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            let folder = field_str(&request, "folder").ok_or_else(|| "invalidRequest".to_string())?;
            let separator = field_str(&request, "separator").ok_or_else(|| "invalidRequest".to_string())?;
            if separator != "/" && separator != "\\" {
                return Err("invalidRequest".to_string());
            }
            string_result(join_normalized(home, folder, separator))
        }
        "tagId" => {
            let prefix = field_str(&request, "prefix").ok_or_else(|| "invalidRequest".to_string())?;
            let slug = field_str(&request, "slug").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(format!("{prefix}{slug}"))
        }
        "tagSlug" => {
            let prefix = field_str(&request, "prefix").ok_or_else(|| "invalidRequest".to_string())?;
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
            let value = match id.strip_prefix(prefix) {
                Some(slug) if is_home_skill_slug(slug) => Value::String(slug.to_string()),
                _ => Value::Null,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_home_skills_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_home_skills_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
