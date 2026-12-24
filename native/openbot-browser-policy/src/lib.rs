use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn str_array<'a>(value: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let items = value.get(key)?.as_array()?;
    let mut out: Vec<&'a str> = Vec::new();
    for item in items {
        out.push(item.as_str()?);
    }
    Some(out)
}

fn has_scheme(value: &str) -> bool {
    let bytes = value.as_bytes();
    match bytes.first() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    let mut index = 1;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b':' {
            return true;
        }
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-')) {
            return false;
        }
        index += 1;
    }
    false
}

fn base_of(code: &str) -> &str {
    match code.split('-').next() {
        Some(base) => base,
        None => code,
    }
}

fn language_codes(codes: &[&str]) -> String {
    let base = base_of;
    let mut expanded: Vec<&str> = Vec::new();
    for (index, code) in codes.iter().enumerate() {
        if !expanded.contains(code) {
            expanded.push(code);
        }
        let next = codes.get(index + 1);
        if code.contains('-')
            && next.is_none_or(|next_code| base(next_code) != base(code))
            && !expanded.contains(&base(code))
        {
            expanded.push(base(code));
        }
    }
    expanded.join(",")
}

fn bp2_op_valid_language_tags(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let values = record
        .get("values")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let canonicals = record
        .get("canonicals")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_str().map(|text| text.to_string())).collect::<Vec<Option<String>>>())
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let canonical = canonicals.get(index).and_then(|entry| entry.as_deref()).unwrap_or("");
        let chars: Vec<char> = canonical.chars().collect();
        let mut letters = 0usize;
        while letters < chars.len() && chars[letters].is_ascii_lowercase() {
            letters += 1;
        }
        let valid = (2..=3).contains(&letters) && (letters == chars.len() || chars.get(letters) == Some(&'-'));
        if valid {
            out.push(Value::String(value.clone()));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn bp_op_diagnostic_url(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("parseOk") != Some(&Value::Bool(true)) {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let cleaned = record.get("cleaned").and_then(Value::as_str).unwrap_or("");
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let units: Vec<u16> = cleaned.encode_utf16().collect();
    let sliced = String::from_utf16_lossy(&units[..limit.min(units.len())]).to_string();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(sliced));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "diagnosticUrl" => bp_op_diagnostic_url(&request),
        "validLanguageTags" => bp2_op_valid_language_tags(&request),
        "requestHeaders" => {
            let mut headers = request
                .get("headers")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(Value::String(user_agent)) = request.get("userAgentValue") {
                let existing: Vec<String> = headers
                    .keys()
                    .filter(|key| key.to_lowercase() == "user-agent" && key.as_str() != "User-Agent")
                    .cloned()
                    .collect();
                for key in existing {
                    headers.remove(&key);
                }
                headers.insert("User-Agent".to_string(), Value::String(user_agent.clone()));
            }
            let protocol = field_str(&request, "protocol").unwrap_or("");
            let hostname = field_str(&request, "hostname").unwrap_or("");
            let gated = protocol == "https:"
                || (protocol == "http:" && matches!(hostname, "localhost" | "127.0.0.1" | "[::1]"));
            if gated {
                let pairs = |key: &str| -> Vec<(String, String)> {
                    request
                        .get(key)
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| {
                                    let pair = item.as_array()?;
                                    Some((
                                        pair.first()?.as_str()?.to_string(),
                                        pair.get(1)?.as_str()?.to_string(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                for (name, value) in pairs("clientHints").into_iter().chain(pairs("highEntropyHints")) {
                    if !headers.keys().any(|known| known.to_lowercase() == name.to_lowercase()) {
                        headers.insert(name, Value::String(value));
                    }
                }
            }
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(Value::Object(headers).to_string()));
            Ok(Value::Object(out))
        }
        "urlHead" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let (error, with_protocol) = if value.is_empty() {
                (Some("required"), String::new())
            } else if (value.chars().count() as f64) > limit {
                (Some("tooLong"), String::new())
            } else if has_scheme(value) {
                (None, value.to_string())
            } else {
                (None, format!("https://{value}"))
            };
            let mut result = Map::new();
            result.insert(
                "error".to_string(),
                error.map_or(Value::Null, |code| Value::String(code.to_string())),
            );
            result.insert("withProtocol".to_string(), Value::String(with_protocol));
            Ok(Value::Object(result))
        }
        "languageCodes" => {
            let codes = str_array(&request, "codes").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(language_codes(&codes)));
            Ok(Value::Object(result))
        }
        "linuxLanguages" => {
            let languages = str_array(&request, "languages").ok_or_else(|| "invalidRequest".to_string())?;
            let valid = str_array(&request, "valid").ok_or_else(|| "invalidRequest".to_string())?;
            let locale_valid = str_array(&request, "localeValid").ok_or_else(|| "invalidRequest".to_string())?;
            let value: Option<String> = if valid.len() == languages.len() {
                None
            } else {
                let locale = locale_valid.first().copied().unwrap_or("en-US");
                let tags: Vec<&str> = if valid.is_empty() {
                    vec![locale]
                } else {
                    valid.clone()
                };
                Some(
                    tags.iter()
                        .map(|tag| tag.replace('-', "_"))
                        .collect::<Vec<_>>()
                        .join(":"),
                )
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "withoutFragment" => {
            let url = field_str(&request, "url").ok_or_else(|| "invalidRequest".to_string())?;
            let value = match url.find('#') {
                Some(index) => &url[..index],
                None => url,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value.to_string()));
            Ok(Value::Object(result))
        }
        "permissionAllowed" => {
            let permission = field_str(&request, "permission").ok_or_else(|| "invalidRequest".to_string())?;
            let result = permission == "clipboard-sanitized-write" || permission == "storage-access";
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_policy_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_policy_next(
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
