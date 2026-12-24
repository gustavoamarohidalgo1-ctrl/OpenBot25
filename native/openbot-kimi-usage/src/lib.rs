use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Provider,
    Oauth,
    None,
}

fn parse_quoted(rest: &str) -> Option<String> {
    let mut chars = rest.chars();
    let quote = chars.next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let body = &rest[quote.len_utf8()..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

fn quoted_value(line: &str, name: &str) -> Option<String> {
    let rest = line.strip_prefix(name)?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=')?;
    parse_quoted(rest.trim_start())
}

fn inline_oauth_key(line: &str) -> Option<String> {
    let rest = line.strip_prefix("oauth")?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=')?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('{')?;
    let bytes = rest.as_bytes();
    let mut result: Option<String> = None;
    let mut index = 0;
    while index + 3 <= bytes.len() {
        if &bytes[index..index + 3] == b"key" {
            let boundary = index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
            if boundary {
                let after = rest[index + 3..].trim_start();
                if let Some(after_eq) = after.strip_prefix('=')
                    && let Some(value) = parse_quoted(after_eq.trim_start())
                {
                    result = Some(value);
                }
            }
        }
        index += 1;
    }
    result
}

fn header_matches(line: &str, oauth: bool) -> bool {
    let Some(rest) = line.strip_prefix('[') else {
        return false;
    };
    let Some(rest) = rest.trim_start().strip_prefix("providers.") else {
        return false;
    };
    let rest = if let Some(rest) = rest.strip_prefix("\"managed:kimi-code\"") {
        rest
    } else if let Some(rest) = rest.strip_prefix("'managed:kimi-code'") {
        rest
    } else {
        return false;
    };
    let rest = if oauth {
        match rest.strip_prefix(".oauth") {
            Some(rest) => rest,
            None => return false,
        }
    } else {
        rest
    };
    let Some(rest) = rest.trim_start().strip_prefix(']') else {
        return false;
    };
    let rest = rest.trim_start();
    rest.is_empty() || rest.starts_with('#')
}

fn managed_provider(config: &str) -> (Option<String>, Option<String>) {
    let mut section = Section::None;
    let mut base_url: Option<String> = None;
    let mut key: Option<String> = None;
    for raw in config.split('\n') {
        let line = raw.trim();
        if line.starts_with('[') {
            section = if header_matches(line, false) {
                Section::Provider
            } else if header_matches(line, true) {
                Section::Oauth
            } else {
                Section::None
            };
            continue;
        }
        match section {
            Section::Provider => {
                if base_url.is_none() {
                    base_url = quoted_value(line, "base_url");
                }
                if key.is_none() {
                    key = inline_oauth_key(line);
                }
            }
            Section::Oauth => {
                if key.is_none() {
                    key = quoted_value(line, "key");
                }
            }
            Section::None => {}
        }
    }
    (base_url, key)
}

fn credential_name(key: &str) -> Option<String> {
    let name = key.strip_prefix("oauth/").unwrap_or(key);
    if !name.is_empty() && !name.contains('/') && !name.contains('\\') && !name.starts_with('.') {
        Some(name.to_string())
    } else {
        None
    }
}

fn api_url(value: &str) -> Option<String> {
    let separator = value.find("://")?;
    if !value[..separator].eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = &value[separator + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let suffix = &rest[authority_end..];
    let hostport = match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            let (username, password) = match userinfo.split_once(':') {
                Some((user, pass)) => (user, pass),
                None => (userinfo, ""),
            };
            if !username.is_empty() || !password.is_empty() {
                return None;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    if hostport.is_empty() {
        return None;
    }
    let (host, port) = match hostport.rfind(':') {
        Some(colon) => {
            let port_text = &hostport[colon + 1..];
            let port = if port_text.is_empty() {
                None
            } else {
                if !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                let parsed = port_text.parse::<u64>().ok()?;
                if parsed > 65_535 {
                    return None;
                }
                Some(parsed)
            };
            (&hostport[..colon], port)
        }
        None => (hostport, None),
    };
    if host.is_empty() {
        return None;
    }
    let hash_pos = suffix.find('#');
    if let Some(hash) = hash_pos
        && hash + 1 < suffix.len()
    {
        return None;
    }
    let query_end = hash_pos.unwrap_or(suffix.len());
    if let Some(query) = suffix[..query_end].find('?')
        && query + 1 < query_end
    {
        return None;
    }
    let path_end = suffix.find(['?', '#']).unwrap_or(suffix.len());
    let path = suffix[..path_end].trim_end_matches('/');
    let port_text = match port {
        Some(parsed) if parsed != 443 => format!(":{parsed}"),
        _ => String::new(),
    };
    Some(format!("https://{}{port_text}{path}", host.to_lowercase()))
}

#[derive(Clone)]
struct Window {
    used_percent: f64,
    duration_mins: Option<f64>,
    resets_at: Option<f64>,
}

fn window_json(window: &Window) -> Value {
    let mut out = Map::new();
    out.insert("usedPercent".to_string(), serde_json::Number::from_f64(window.used_percent).map_or(Value::Null, Value::Number));
    out.insert(
        "windowDurationMins".to_string(),
        window.duration_mins.and_then(serde_json::Number::from_f64).map_or(Value::Null, Value::Number),
    );
    out.insert(
        "resetsAt".to_string(),
        window.resets_at.and_then(serde_json::Number::from_f64).map_or(Value::Null, Value::Number),
    );
    Value::Object(out)
}

fn percent(value: f64) -> f64 {
    value.clamp(0.0, 100.0)
}

fn count_field(record: &Map<String, Value>, key: &str) -> Result<Option<f64>, ()> {
    match record.get(key) {
        None => Ok(None),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() => Ok(Some(value)),
            _ => Err(()),
        },
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(Some(0.0));
            }
            match trimmed.parse::<f64>() {
                Ok(value) if value.is_finite() => Ok(Some(value)),
                _ => Err(()),
            }
        }
        Some(_) => Err(()),
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_seconds(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let mut index = 19;
    let mut millis: i64 = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return None;
        }
        let fraction = &text[start..(start + 3).min(index)];
        let mut padded = fraction.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_seconds: i64 = match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
            0
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let tz_hour = digits(index, 2)?;
            index += 2;
            let tz_minute = if bytes.get(index) == Some(&b':') {
                index += 1;
                digits(index, 2)?
            } else {
                digits(index, 2)?
            };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return None;
            }
            sign * (tz_hour * 3_600 + tz_minute * 60)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millis != 0) {
        return None;
    }
    let days = days_from_civil(year, month, 1) + (day - 1);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some((seconds * 1_000 + millis) as f64 / 1_000.0)
}

fn resets_at_field(record: &Map<String, Value>, key: &str) -> Result<Option<f64>, ()> {
    match record.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(parse_iso_seconds(text)),
        Some(_) => Err(()),
    }
}

fn detail_window(value: Option<&Value>, duration_mins: Option<f64>) -> Option<Window> {
    let record = value.and_then(Value::as_object)?;
    let limit = count_field(record, "limit").ok()??;
    let used = count_field(record, "used").ok()?;
    let remaining = count_field(record, "remaining").ok()?;
    let resets_at = resets_at_field(record, "resetTime").ok()?;
    let spent = used.or_else(|| remaining.map(|r| limit - r))?;
    if limit <= 0.0 {
        return None;
    }
    Some(Window { used_percent: percent(spent / limit * 100.0), duration_mins, resets_at })
}

fn ratio_window(value: Option<&Value>, duration_mins: f64) -> Option<Window> {
    let record = value.and_then(Value::as_object)?;
    let used_ratio = count_field(record, "used_ratio").ok()??;
    let resets_at = resets_at_field(record, "reset_time").ok()?;
    Some(Window {
        used_percent: percent(used_ratio * 100.0),
        duration_mins: Some(duration_mins),
        resets_at,
    })
}

fn time_unit_mins(unit: &str) -> Option<f64> {
    match unit {
        "TIME_UNIT_MINUTE" => Some(1.0),
        "TIME_UNIT_HOUR" => Some(60.0),
        "TIME_UNIT_DAY" => Some(1_440.0),
        _ => None,
    }
}

fn rolling_window(items: &[Value]) -> Option<Window> {
    let mut shortest: Option<Window> = None;
    for item in items {
        let record = item.as_object();
        let window_record = record.and_then(|entry| entry.get("window")).and_then(Value::as_object);
        let mins: Option<f64> = window_record.and_then(|window| {
            let duration = count_field(window, "duration").ok()??;
            let unit = window.get("timeUnit").and_then(Value::as_str)?;
            time_unit_mins(unit).map(|factor| duration * factor)
        });
        let detail_value = record
            .and_then(|entry| entry.get("detail"))
            .filter(|detail| detail.as_object().is_some())
            .unwrap_or(item);
        if let Some(reading) = detail_window(Some(detail_value), mins) {
            let better = match &shortest {
                None => true,
                Some(current) => mins.unwrap_or(f64::INFINITY) < current.duration_mins.unwrap_or(f64::INFINITY),
            };
            if better {
                shortest = Some(reading);
            }
        }
    }
    shortest
}

fn get_record<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let record = value.as_object()?;
    let inner = record.get(key)?;
    inner.as_object()?;
    Some(inner)
}

fn get_array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    match value.as_object().and_then(|record| record.get(key)).and_then(Value::as_array) {
        Some(items) => items,
        None => &[],
    }
}

fn binding_is_monthly(weekly: &Window, monthly: &Window) -> bool {
    if weekly.used_percent >= 100.0 && monthly.used_percent >= 100.0 {
        return monthly.resets_at.unwrap_or(f64::INFINITY) >= weekly.resets_at.unwrap_or(f64::INFINITY);
    }
    monthly.used_percent > weekly.used_percent
}

fn rate_limits(value: &Value) -> Value {
    let usages = get_record(value, "usages");
    let limits = get_array(value, "limits");
    let primary = rolling_window(limits).or_else(|| {
        ratio_window(usages.and_then(|record| record.get("limit_5h")), 300.0)
    });
    let weekly = detail_window(get_record(value, "usage"), Some(10_080.0))
        .or_else(|| ratio_window(usages.and_then(|record| record.get("limit_7d")), 10_080.0));
    let monthly = ratio_window(usages.and_then(|record| record.get("limit_month_total")), 43_200.0);
    let (secondary, tertiary) = match (&weekly, &monthly) {
        (Some(week), Some(month)) => {
            if binding_is_monthly(week, month) {
                (Some(month.clone()), Some(week.clone()))
            } else {
                (Some(week.clone()), Some(month.clone()))
            }
        }
        (Some(week), None) => (Some(week.clone()), None),
        (None, Some(month)) => (Some(month.clone()), None),
        (None, None) => (None, None),
    };
    let mut result = Map::new();
    if primary.is_none() && secondary.is_none() {
        result.insert("rateLimits".to_string(), Value::Null);
        result.insert("rateLimitsByLimitId".to_string(), Value::Null);
        return Value::Object(result);
    }
    let mut limits_out = Map::new();
    limits_out.insert("limitId".to_string(), Value::String("kimi".to_string()));
    limits_out.insert("primary".to_string(), primary.as_ref().map_or(Value::Null, window_json));
    limits_out.insert("secondary".to_string(), secondary.as_ref().map_or(Value::Null, window_json));
    result.insert("rateLimits".to_string(), Value::Object(limits_out));
    if let Some(tertiary_window) = &tertiary {
        result.insert("tertiary".to_string(), window_json(tertiary_window));
    }
    result.insert("rateLimitsByLimitId".to_string(), Value::Null);
    Value::Object(result)
}

fn decode_token(text: &str) -> Value {
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return Value::Null;
    };
    let Some(record) = parsed.as_object() else {
        return Value::Null;
    };
    let Some(access_token) = record.get("access_token").and_then(Value::as_str).filter(|item| !item.is_empty()) else {
        return Value::Null;
    };
    let refresh_token = match record.get("refresh_token") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(item)) => Value::String(item.clone()),
        Some(_) => return Value::Null,
    };
    let expires_at = match record.get("expires_at") {
        None => Value::Null,
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() => serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number),
            _ => return Value::Null,
        },
        Some(_) => return Value::Null,
    };
    let mut token = Map::new();
    token.insert("accessToken".to_string(), Value::String(access_token.to_string()));
    token.insert("refreshToken".to_string(), refresh_token);
    token.insert("expiresAt".to_string(), expires_at);
    Value::Object(token)
}

fn join_normalized(root: &str, rest: &str) -> String {
    let combined = if root.is_empty() {
        rest.to_string()
    } else if root.ends_with('/') {
        format!("{root}{rest}")
    } else {
        format!("{root}/{rest}")
    };
    let absolute = combined.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if absolute {
        format!("/{}", parts.join("/"))
    } else if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn home_directory(share_dir: Option<&str>, code_home: Option<&str>, home: &str, python: bool) -> String {
    let env_value = if python { share_dir } else { code_home };
    let trimmed = env_value.unwrap_or("").trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    join_normalized(home, if python { ".kimi" } else { ".kimi-code" })
}

fn ku_op_rolling_window(request: &Value) -> Result<Value, String> {
    let items = request.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut best: Option<Value> = None;
    let mut best_mins = f64::INFINITY;
    for item in &items {
        let Some(reading) = item.get("reading").filter(|value| !value.is_null()) else {
            continue;
        };
        let mins = item.get("mins").and_then(Value::as_f64).unwrap_or(f64::INFINITY);
        if best.is_none() || mins < best_mins {
            best = Some(reading.clone());
            best_mins = mins;
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), best.unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn ku_op_detail_window(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut result = Map::new();
    let null_result = |result: &mut Map<String, Value>| {
        result.insert("value".to_string(), Value::Null);
    };
    if record.get("decoded") == Some(&Value::Bool(false)) {
        null_result(&mut result);
        return Ok(Value::Object(result));
    }
    let limit = record.get("limit").and_then(Value::as_f64);
    let used = record.get("used").and_then(Value::as_f64);
    let remaining = record.get("remaining").and_then(Value::as_f64);
    let spent = used.or_else(|| match (limit, remaining) {
        (Some(l), Some(r)) => Some(l - r),
        _ => None,
    });
    let Some(limit_value) = limit else {
        null_result(&mut result);
        return Ok(Value::Object(result));
    };
    if limit_value <= 0.0 {
        null_result(&mut result);
        return Ok(Value::Object(result));
    }
    let Some(spent_value) = spent else {
        null_result(&mut result);
        return Ok(Value::Object(result));
    };
    let percent = ((spent_value / limit_value) * 100.0).clamp(0.0, 100.0);
    let mut out = Map::new();
    out.insert("usedPercent".to_string(), Value::from(percent));
    out.insert(
        "windowDurationMins".to_string(),
        record.get("windowDurationMins").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "resetsAt".to_string(),
        record
            .get("resetMs")
            .and_then(Value::as_f64)
            .map(|ms| Value::from(ms / 1000.0))
            .unwrap_or(Value::Null),
    );
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    match op {
        "detailWindow" => ku_op_detail_window(&request),
        "rollingWindow" => ku_op_rolling_window(&request),
        "managedProvider" => {
            let config = request.get("config").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let (base_url, key) = managed_provider(config);
            let mut result = Map::new();
            result.insert("baseUrl".to_string(), base_url.map_or(Value::Null, Value::String));
            result.insert("key".to_string(), key.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "apiUrl" => {
            let base_url = request.get("baseUrl").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("apiUrl".to_string(), api_url(base_url).map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "rateLimits" => {
            let value = request.get("value").cloned().unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert("result".to_string(), rate_limits(&value));
            Ok(Value::Object(result))
        }
        "decodeToken" => {
            let text = request.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("token".to_string(), decode_token(text));
            Ok(Value::Object(result))
        }
        "homeDirectory" => {
            let home = request.get("home").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let python = request.get("python").and_then(Value::as_bool).ok_or_else(|| "invalidRequest".to_string())?;
            let share_dir = match request.get("shareDir") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return Err("invalidRequest".to_string()),
            };
            let code_home = match request.get("codeHome") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return Err("invalidRequest".to_string()),
            };
            let mut result = Map::new();
            result.insert("homeDir".to_string(), Value::String(home_directory(share_dir, code_home, home, python)));
            Ok(Value::Object(result))
        }
        "joinPath" => {
            let base = request.get("base").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let parts = request.get("parts").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let mut path = base.to_string();
            for part in parts {
                let part = part.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                path = join_normalized(&path, part);
            }
            let mut result = Map::new();
            result.insert("path".to_string(), Value::String(path));
            Ok(Value::Object(result))
        }
        "credentialName" => {
            let key = request.get("key").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("name".to_string(), credential_name(key).map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "tokenHash" => {
            let refresh = request.get("refreshToken").and_then(Value::as_str);
            let access = request.get("accessToken").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let token = refresh.unwrap_or(access);
            let digest = Sha256::digest(token.as_bytes());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(hex));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_kimi_usage_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_kimi_usage_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
