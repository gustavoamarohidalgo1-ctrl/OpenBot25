use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const GREASE_CHARACTERS: [&str; 11] = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"];
const GREASE_VERSIONS: [&str; 3] = ["8", "99", "24"];

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn strip_product_tokens(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if is_space(bytes[index]) {
            let rest = &value[index + 1..];
            let token_len = if rest.starts_with("Electron/") {
                Some("Electron/".len())
            } else if rest.starts_with("OpenBot/") {
                Some("OpenBot/".len())
            } else {
                None
            };
            if let Some(token_len) = token_len {
                let mut end = index + 1 + token_len;
                while end < bytes.len() && !is_space(bytes[end]) {
                    end += 1;
                }
                if end > index + 1 + token_len {
                    index = end;
                    continue;
                }
            }
        }
        let next = value[index..].chars().next().unwrap();
        out.push(next);
        index += next.len_utf8();
    }
    out
}

fn normalize_chrome_version(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if is_space(bytes[index]) && value[index + 1..].starts_with("Chrome/") {
            let digits_start = index + 1 + "Chrome/".len();
            let mut digits_end = digits_start;
            while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
                digits_end += 1;
            }
            if digits_end > digits_start && bytes.get(digits_end) == Some(&b'.') {
                let mut run_end = digits_end + 1;
                while run_end < bytes.len() && (bytes[run_end].is_ascii_digit() || bytes[run_end] == b'.') {
                    run_end += 1;
                }
                if run_end > digits_end + 1 {
                    let mut out = String::from(&value[..digits_end]);
                    out.push_str(".0.0.0");
                    out.push_str(&value[run_end..]);
                    return out;
                }
            }
        }
        index += value[index..].chars().next().map_or(1, |ch| ch.len_utf8());
    }
    value.to_string()
}

fn normalize_linux(value: &str) -> String {
    let needle = "(X11; Linux ";
    let mut from = 0usize;
    while let Some(found) = value[from..].find(needle) {
        let start = from + found;
        let content_start = start + needle.len();
        let bytes = value.as_bytes();
        let mut end = content_start;
        while end < bytes.len() && bytes[end] != b')' && bytes[end] != b';' {
            end += value[end..].chars().next().map_or(1, |ch| ch.len_utf8());
        }
        if end > content_start && bytes.get(end) == Some(&b')') {
            let mut out = String::from(&value[..start]);
            out.push_str("(X11; Linux x86_64)");
            out.push_str(&value[end + 1..]);
            return out;
        }
        from = start + 1;
    }
    value.to_string()
}

fn session_user_agent(value: &str) -> String {
    let stripped = strip_product_tokens(value);
    let chromed = normalize_chrome_version(&stripped);
    normalize_linux(&chromed)
}

fn parse_int_major(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    let mut negative = false;
    if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
        negative = bytes[pos] == b'-';
        pos += 1;
    }
    let digits_start = pos;
    let mut value: i128 = 0;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        value = value.saturating_mul(10).saturating_add((bytes[pos] - b'0') as i128);
        pos += 1;
    }
    if pos == digits_start {
        return None;
    }
    let signed = if negative { -value } else { value };
    Some(signed.clamp(i64::MIN as i128, i64::MAX as i128) as i64)
}

fn indexed(items: &[&str], index: Option<i64>) -> String {
    match index {
        Some(value) if value >= 0 && (value as usize) < items.len() => items[value as usize].to_string(),
        _ => "undefined".to_string(),
    }
}

fn remainder(major: Option<i64>, length: i64) -> Option<i64> {
    major.map(|value| value % length)
}

fn brand_header(chrome_version: &str, full: bool) -> String {
    let major = parse_int_major(chrome_version);
    let grease_version = indexed(&GREASE_VERSIONS, remainder(major, 3));
    let full_grease = if full {
        format!("{grease_version}.0.0.0")
    } else {
        grease_version
    };
    let first_char = indexed(&GREASE_CHARACTERS, remainder(major, 11));
    let next_major = major.map(|value| value.wrapping_add(1));
    let second_char = indexed(&GREASE_CHARACTERS, remainder(next_major, 11));
    let grease = format!("\"Not{first_char}A{second_char}Brand\";v=\"{full_grease}\"");
    let major_text = major.map_or_else(|| "NaN".to_string(), |value| value.to_string());
    let chromium_value = if full {
        chrome_version.to_string()
    } else {
        major_text
    };
    let chromium = format!("\"Chromium\";v=\"{chromium_value}\"");
    let even = major.is_some_and(|value| value % 2 == 0);
    if even {
        format!("{grease}, {chromium}")
    } else {
        format!("{chromium}, {grease}")
    }
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn record_result(hints: Map<String, Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("hints".to_string(), Value::Object(hints));
    Ok(Value::Object(result))
}

fn bi_op_brand_header(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let chrome_version = record.get("chromeVersion").and_then(Value::as_str).unwrap_or("");
    let full = record.get("full") == Some(&Value::Bool(true));
    let grease_versions = record
        .get("greaseVersions")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let grease_characters = record
        .get("greaseCharacters")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let major = chrome_version
        .trim_start()
        .chars()
        .skip_while(|character| *character == '+' || *character == '-')
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>()
        .parse::<f64>()
        .unwrap_or(f64::NAN);
    let negative = chrome_version.trim_start().starts_with('-');
    let major = if negative && major.is_finite() { -major } else { major };
    let at = |list: &[String], index: f64| -> String {
        if index.is_finite() && index.fract() == 0.0 && index >= 0.0 && index < list.len() as f64 {
            list[index as usize].clone()
        } else {
            "undefined".to_string()
        }
    };
    let modulo = |value: f64, divisor: usize| -> f64 {
        if divisor == 0 {
            f64::NAN
        } else {
            value % divisor as f64
        }
    };
    let grease_version = at(&grease_versions, modulo(major, grease_versions.len()));
    let first_char = at(&grease_characters, modulo(major, grease_characters.len()));
    let second_char = at(&grease_characters, modulo(major + 1.0, grease_characters.len()));
    let grease = format!(
        "\"Not{}A{}Brand\";v=\"{}\"",
        first_char,
        second_char,
        if full {
            format!("{}.0.0.0", grease_version)
        } else {
            grease_version.clone()
        }
    );
    let major_text = if major.is_nan() {
        "NaN".to_string()
    } else if major.fract() == 0.0 && major.abs() < 1e21 {
        format!("{}", major as i64)
    } else {
        format!("{}", major)
    };
    let chromium = format!(
        "\"Chromium\";v=\"{}\"",
        if full {
            chrome_version.to_string()
        } else {
            major_text.clone()
        }
    );
    let text = if major % 2.0 == 0.0 {
        format!("{}, {}", grease, chromium)
    } else {
        format!("{}, {}", chromium, grease)
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "browserBrandHeader" => bi_op_brand_header(&request),
        "sessionUserAgent" => {
            let user_agent = field_str(&request, "userAgent").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(session_user_agent(user_agent))
        }
        "requestUserAgent" => {
            let user_agent = field_str(&request, "userAgent").ok_or_else(|| "invalidRequest".to_string())?;
            let electron_version =
                field_str(&request, "electronVersion").ok_or_else(|| "invalidRequest".to_string())?;
            let hostname = field_opt_str(&request, "hostname").ok_or_else(|| "invalidRequest".to_string())?;
            let clean = session_user_agent(user_agent);
            if hostname.as_deref() != Some("accounts.google.com") {
                return string_result(clean);
            }
            let result = match clean.find("Chrome/") {
                Some(start) => {
                    let run_start = start + "Chrome/".len();
                    let bytes = clean.as_bytes();
                    let mut end = run_start;
                    while end < bytes.len() && !is_space(bytes[end]) {
                        end += 1;
                    }
                    if end > run_start {
                        format!("{} Electron/{}{}", &clean[..end], electron_version, &clean[end..])
                    } else {
                        clean
                    }
                }
                None => clean,
            };
            string_result(result)
        }
        "clientHints" => {
            let chrome_version = field_str(&request, "chromeVersion").ok_or_else(|| "invalidRequest".to_string())?;
            let platform = field_str(&request, "platform").ok_or_else(|| "invalidRequest".to_string())?;
            let platform_name = if platform == "darwin" {
                "macOS"
            } else if platform == "win32" {
                "Windows"
            } else {
                "Linux"
            };
            let mut hints = Map::new();
            hints.insert(
                "Sec-CH-UA".to_string(),
                Value::String(brand_header(chrome_version, false)),
            );
            hints.insert("Sec-CH-UA-Mobile".to_string(), Value::String("?0".to_string()));
            hints.insert(
                "Sec-CH-UA-Platform".to_string(),
                Value::String(format!("\"{platform_name}\"")),
            );
            record_result(hints)
        }
        "highEntropyHints" => {
            let chrome_version = field_str(&request, "chromeVersion").ok_or_else(|| "invalidRequest".to_string())?;
            let platform = field_str(&request, "platform").ok_or_else(|| "invalidRequest".to_string())?;
            let arch = field_str(&request, "arch").ok_or_else(|| "invalidRequest".to_string())?;
            let system_version = field_str(&request, "systemVersion").ok_or_else(|| "invalidRequest".to_string())?;
            let mut hints = Map::new();
            hints.insert(
                "Sec-CH-UA-Full-Version-List".to_string(),
                Value::String(brand_header(chrome_version, true)),
            );
            hints.insert(
                "Sec-CH-UA-Full-Version".to_string(),
                Value::String(format!("\"{chrome_version}\"")),
            );
            hints.insert("Sec-CH-UA-Model".to_string(), Value::String("\"\"".to_string()));
            hints.insert("Sec-CH-UA-WoW64".to_string(), Value::String("?0".to_string()));
            hints.insert(
                "Sec-CH-UA-Form-Factors".to_string(),
                Value::String("\"Desktop\"".to_string()),
            );
            let arch_name: Option<&str> = match arch {
                "arm64" => Some("arm"),
                "x64" => Some("x86"),
                _ => None,
            };
            if let Some(arch_name) = arch_name {
                hints.insert(
                    "Sec-CH-UA-Arch".to_string(),
                    Value::String(format!("\"{arch_name}\"")),
                );
                hints.insert("Sec-CH-UA-Bitness".to_string(), Value::String("\"64\"".to_string()));
            }
            let bytes = system_version.as_bytes();
            let mut pos = 0usize;
            let read_digits = |pos: &mut usize| -> Option<String> {
                let start = *pos;
                while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
                    *pos += 1;
                }
                if *pos == start {
                    None
                } else {
                    Some(system_version[start..*pos].to_string())
                }
            };
            let first = read_digits(&mut pos);
            if platform == "linux" {
                hints.insert(
                    "Sec-CH-UA-Platform-Version".to_string(),
                    Value::String("\"\"".to_string()),
                );
            } else if platform == "darwin" && first.is_some() {
                let first = first.unwrap();
                let mut second: Option<String> = None;
                let mut third: Option<String> = None;
                if bytes.get(pos) == Some(&b'.') {
                    pos += 1;
                    second = read_digits(&mut pos);
                    if second.is_some() && bytes.get(pos) == Some(&b'.') {
                        pos += 1;
                        third = read_digits(&mut pos);
                    }
                }
                hints.insert(
                    "Sec-CH-UA-Platform-Version".to_string(),
                    Value::String(format!(
                        "\"{}.{}.{}\"",
                        first,
                        second.as_deref().unwrap_or("0"),
                        third.as_deref().unwrap_or("0")
                    )),
                );
            }
            record_result(hints)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_identity_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_identity_next(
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
